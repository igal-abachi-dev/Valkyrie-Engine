// Puts the parts of the light together into the picture that is shown.

#include "light.hlsli"

struct Constants
{
    uint frame;
    uint scene;
    uint distance;
    uint normal;
    uint colour;
    uint extra;
    uint glow;
    uint sun_light;
    uint lamp_light;
    uint smooth;
    uint into;
};
ConstantBuffer<Constants> c : register(b0);

float3 encode(float3 linear_colour)
{
    float3 v = saturate(linear_colour);
    return select(v <= 0.0031308, v * 12.92, 1.055 * pow(v, 1.0 / 2.4) - 0.055);
}

[numthreads(8, 8, 1)]
void composite(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    Frame f = frames[0];
    if (id.x >= f.width || id.y >= f.height)
        return;
    StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
    Scene s = scenes[0];
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    RWTexture2D<unorm float4> into = ResourceDescriptorHeap[c.into];
    if (distances[id.xy] <= 0)
    {
        into[id.xy] = float4(encode(s.sky.rgb), 1);
        return;
    }
    Texture2D<float4> colours = ResourceDescriptorHeap[c.colour];
    Texture2D<float4> extras = ResourceDescriptorHeap[c.extra];
    Texture2D<float4> glows = ResourceDescriptorHeap[c.glow];
    float3 albedo = colours[id.xy].rgb;
    albedo *= albedo;
    float4 extra = extras[id.xy];
    float3 lit = albedo;
    if (extra.b < 0.5)
    {
        Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
        Texture2D<float4> suns = ResourceDescriptorHeap[c.sun_light];
        Texture2D<float4> lamps = ResourceDescriptorHeap[c.lamp_light];
        Texture2D<float2> through = ResourceDescriptorHeap[c.smooth];
        float3 normal = unpack_normal(normals[id.xy]);
        float2 share = through[id.xy];
        // Light from all round: more from above than from below.
        float3 around = s.around.rgb * (0.6 + 0.4 * normal.y) * extra.g;
        lit = suns[id.xy].rgb * share.x + lamps[id.xy].rgb * share.y + albedo * around;
    }
    into[id.xy] = float4(encode(lit + glows[id.xy].rgb), 1);
}
