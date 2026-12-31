// Puts the parts of the light together: what each surface sends to the eye, the sky where there
// is none, and the air in between.

#include "light.hlsli"
#include "sky.hlsli"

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
    uint dome;
    uint into;
};
ConstantBuffer<Constants> c : register(b0);

// Stars in their places on a turning sphere of directions.
float stars(float3 d)
{
    float3 p = d * 220;
    int3 cell = int3(floor(p));
    uint h = uint(cell.x) * 73856093u ^ uint(cell.y) * 19349663u ^ uint(cell.z) * 83492791u;
    h = (h ^ (h >> 13)) * 1274126177u;
    if ((h & 255) > 3)
        return 0;
    float3 middle = float3(cell) + 0.5;
    return saturate(1 - length(p - middle) * 2.2) * (0.3 + float((h >> 8) & 255) / 255);
}

float3 sky_colour(Scene s, Texture2D<float4> dome, float3 d, float pixel)
{
    float4 sky = sky_at(dome, d);
    float3 colour = sky.rgb;
    float3 to_light = normalize(s.sun_towards.xyz);
    // The sun or the moon as a disk, as large as the real ones, through the clouds.
    float away = acos(saturate(dot(d, to_light)));
    float disk = saturate((0.0047 - away) / max(pixel, 1e-4) + 0.5);
    colour += disk * sky.a * lerp(s.sun_colour.rgb * 30, float3(0.9, 0.95, 1.0), s.night);
    colour += s.night * sky.a * stars(d) * saturate(d.y * 5) * 0.7;
    if (d.y < 0.05)
        colour = lerp(haze_at(dome, d), colour, smoothstep(0.0, 0.05, d.y));
    return colour;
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
    Texture2D<float4> dome = ResourceDescriptorHeap[c.dome];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.into];
    float3 ray = ray_through(f.view, id.xy, uint2(f.width, f.height));
    float3 direction = normalize(ray);
    float distance = distances[id.xy];
    if (distance <= 0)
    {
        float pixel = 2 * length(f.view.right.xyz) / f.width;
        into[id.xy] = float4(sky_colour(s, dome, direction, pixel), 0);
        return;
    }
    Texture2D<float4> colours = ResourceDescriptorHeap[c.colour];
    Texture2D<float4> extras = ResourceDescriptorHeap[c.extra];
    Texture2D<float4> glows = ResourceDescriptorHeap[c.glow];
    float3 albedo = colours[id.xy].rgb;
    albedo *= albedo;
    float4 extra = extras[id.xy];
    // Unlit things are shown as they are, without air or exposure.
    if (extra.b > 0.5)
    {
        into[id.xy] = float4(albedo + glows[id.xy].rgb, 1);
        return;
    }
    Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
    Texture2D<float4> suns = ResourceDescriptorHeap[c.sun_light];
    Texture2D<float4> lamps = ResourceDescriptorHeap[c.lamp_light];
    Texture2D<float2> through = ResourceDescriptorHeap[c.smooth];
    float3 normal = unpack_normal(normals[id.xy]);
    float2 share = through[id.xy];
    // Light from all round: more from above than from below.
    float3 around = sky_at(dome, float3(0, 1, 0)).rgb * (0.5 + 0.2 * normal.y) * extra.g;
    float3 lit = suns[id.xy].rgb * share.x + lamps[id.xy].rgb * share.y + albedo * around + glows[id.xy].rgb;
    float away = distance * length(ray);
    float clear = clear_air(s.fog, s.eye_world.y, direction, away);
    into[id.xy] = float4(lerp(haze_at(dome, direction), lit, clear), 0);
}
