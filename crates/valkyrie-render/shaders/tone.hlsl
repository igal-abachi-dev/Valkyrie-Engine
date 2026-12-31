// Turns the light into what a screen shows: the glow around bright things, the eye's exposure,
// and the screen's curve.

#include "light.hlsli"

struct Constants
{
    uint hdr;
    uint bloom;
    uint exposure;
    uint bloom_share; // thousandths
    uint scene;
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

// The grade, on the light as the eye has taken it in. Saturation and contrast come before the
// curve that brings it under white, so that bright things roll off and do not clip; lift, gamma,
// gain and vignette come after it. `at` is the place on the screen, 0 to 1.
float3 grade(Scene s, float3 v, float2 at, float2 size)
{
    v *= s.tint.rgb;
    v = max(lerp(dot(v, float3(0.2126, 0.7152, 0.0722)), v, s.tint.w), 0);
    v = 0.18 * pow(v / 0.18, s.contrast);
    v = saturate(shoulder(v));
    v = v * s.gain.rgb + s.lift.rgb * (1 - v);
    v = pow(max(v, 0), 1 / s.gamma.rgb);
    // 0 in the middle, 1 in the corners whatever the shape of the screen.
    float out_to = length((at - 0.5) * size) / length(0.5 * size);
    return v * (1 - s.lift.w * smoothstep(0.35, 1.0, out_to));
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
    StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
    Scene s = scenes[0];
    float2 at = (float2(id.xy) + 0.5) / float2(size);
    float4 light = hdr[id.xy];
    float3 colour = light.rgb;
    float grain = 0;
    // Alpha 1: shown as it is.
    if (light.a <= 0.5)
    {
        // Red is taken from a little farther out and blue from a little farther in.
        if (s.graded != 0 && s.gain.w > 0)
        {
            float2 parted = (at - 0.5) * s.gain.w * 0.012;
            colour.r = hdr.SampleLevel(smooth_edge, at + parted, 0).r;
            colour.b = hdr.SampleLevel(smooth_edge, at - parted, 0).b;
        }
        float3 spilled = bloom.SampleLevel(smooth_edge, at, 0).rgb / 5;
        colour = lerp(colour, spilled, c.bloom_share / 1000.0) * exposure[0];
        if (s.graded != 0)
        {
            colour = grade(s, colour, at, float2(size));
            // The same grain for the same frame and pixel.
            uint seed = seed_for(id.xy, s.frame_index, 17);
            grain = (rnd(seed) - 0.5) * s.gamma.w * 0.12;
        }
        else
            colour = shoulder(colour);
    }
    into[id.xy] = float4(encode(colour) + grain, 1);
}
