// Puts the parts of the light together: what each surface sends to the eye, the sky where there
// is none, and the air in between.

#include "light.hlsli"
#include "sky.hlsli"
#include "air.hlsli"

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
    uint bounced;  // half size: light that bounced once
    uint mirrored; // what mirrors show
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

// The half size bounce light at a full size pixel: of the four around it, those on its surface.
float3 bounced_at(Frame f, Scene s, int2 pixel, float distance, float3 normal)
{
    Texture2D<float4> bounced = ResourceDescriptorHeap[c.bounced];
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
    uint2 size = uint2(f.width, f.height);
    int2 last = int2((size + 1) / 2) - 1;
    float2 at = (float2(pixel) + 0.5) * 0.5 - 0.5;
    int2 base = int2(floor(at));
    float2 t = at - base;
    float3 position = f.view.eye.xyz + ray_through(f.view, pixel, size) * distance;
    float3 sum = 0;
    float weight = 0;
    for (uint k = 0; k < 4; k++)
    {
        int2 q = clamp(base + int2(k & 1, k >> 1), 0, last);
        uint2 through = full_pixel(size, s.frame_index, q);
        float other = distances[through];
        if (other <= 0)
            continue;
        float3 there = f.view.eye.xyz + ray_through(f.view, through, size) * other;
        float w = (((k & 1) != 0 ? t.x : 1 - t.x) * ((k >> 1) != 0 ? t.y : 1 - t.y) + 1e-3)
                  * pow(saturate(dot(normal, unpack_normal(normals[through]))), 32)
                  * exp(-abs(dot(there - position, normal)) / (0.01 * distance + 0.02));
        sum += bounced[q].rgb * w;
        weight += w;
    }
    return weight > 1e-6 ? sum / weight : bounced[clamp(pixel / 2, 0, last)].rgb;
}

// The sky or the air over what the reference added up in `bounced`.
[numthreads(8, 8, 1)]
void composite_reference(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    Frame f = frames[0];
    if (id.x >= f.width || id.y >= f.height)
        return;
    StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
    Scene s = scenes[0];
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    Texture2D<float4> dome = ResourceDescriptorHeap[c.dome];
    Texture2D<float4> extras = ResourceDescriptorHeap[c.extra];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.into];
    float3 ray = ray_through(f.view, id.xy, uint2(f.width, f.height));
    float3 direction = normalize(ray);
    float2 uv = (id.xy + 0.5) / float2(f.width, f.height);
    float distance = distances[id.xy];
    if (distance <= 0)
    {
        float3 sky = sky_colour(s, dome, direction, 2 * length(f.view.right.xyz) / f.width);
        into[id.xy] = float4(through_air(f, s, dome, uv, ray, AIR_FAR, sky, false), 0);
        return;
    }
    if (extras[id.xy].b > 0.5)
    {
        Texture2D<float4> colours = ResourceDescriptorHeap[c.colour];
        Texture2D<float4> glows = ResourceDescriptorHeap[c.glow];
        float3 albedo = colours[id.xy].rgb;
        into[id.xy] = float4(albedo * albedo + glows[id.xy].rgb, 1);
        return;
    }
    StructuredBuffer<float4> sum = ResourceDescriptorHeap[c.bounced];
    float4 total = sum[id.y * f.width + id.x];
    into[id.xy] = float4(through_air(f, s, dome, uv, ray, distance, total.rgb / max(total.a, 1), true), 0);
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
    float2 uv = (id.xy + 0.5) / float2(f.width, f.height);
    float distance = distances[id.xy];
    if (distance <= 0)
    {
        float pixel = 2 * length(f.view.right.xyz) / f.width;
        float3 sky = sky_colour(s, dome, direction, pixel);
        into[id.xy] = float4(through_air(f, s, dome, uv, ray, AIR_FAR, sky, false), 0);
        return;
    }
    Texture2D<float4> colours = ResourceDescriptorHeap[c.colour];
    Texture2D<float4> extras = ResourceDescriptorHeap[c.extra];
    Texture2D<float4> glows = ResourceDescriptorHeap[c.glow];
    float3 albedo = colours[id.xy].rgb;
    albedo *= albedo;
    float4 extra = extras[id.xy];
    Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
    // A cartoon's dark lines: along the near side of an edge, and along a sharp turn.
    bool outlined = false;
    if (s.outline > 0 && !(extra.b > 0.5 && extra.a > 0.5))
    {
        int width = max(int(round(s.outline)), 1);
        int2 size = int2(f.width, f.height);
        float3 normal_here = unpack_normal(normals[id.xy]);
        float3 position = f.view.eye.xyz + ray * distance;
        static const int2 SIDES[4] = { int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1) };
        for (uint k = 0; k < 4 && !outlined; k++)
        {
            int2 q = clamp(int2(id.xy) + SIDES[k] * width, 0, size - 1);
            float other = distances[q];
            // A line or a word beside a surface is no edge of it.
            float4 beside = extras[q];
            if (beside.b > 0.5 && beside.a > 0.5)
                continue;
            if (other <= 0)
            {
                outlined = true;
                break;
            }
            float3 there = f.view.eye.xyz + ray_through(f.view, q, uint2(size)) * other;
            // Off the plane of this surface and farther: something ends here.
            float off = abs(dot(there - position, normal_here));
            outlined = (other > distance && off > 0.02 * distance + 0.05)
                       || (off < 0.02 * distance + 0.05 && dot(unpack_normal(normals[q]), normal_here) < 0.5);
        }
    }
    // Unlit things are shown as they are, without air or exposure.
    if (extra.b > 0.5)
    {
        into[id.xy] = float4((albedo + glows[id.xy].rgb) * (outlined ? 1 - saturate(s.outline) : 1), 1);
        return;
    }
    Texture2D<float4> suns = ResourceDescriptorHeap[c.sun_light];
    Texture2D<float4> lamps = ResourceDescriptorHeap[c.lamp_light];
    Texture2D<float4> through = ResourceDescriptorHeap[c.smooth];
    float3 normal = unpack_normal(normals[id.xy]);
    float4 share = through[id.xy];
    Texture2D<float4> mirrors = ResourceDescriptorHeap[c.mirrored];
    float metal = extra.r;
    float rough = colours[id.xy].a;
    float3 soft = bounced_at(f, s, id.xy, distance, normal) * extra.g;
    float3 lit = suns[id.xy].rgb * share.x + lamps[id.xy].rgb * share.yzw + glows[id.xy].rgb + albedo * (1 - metal) * soft;
    float3 strength = mirror_strength(normal, -direction, rough, albedo, metal, extra.a > 0.5);
    if (max(strength.x, max(strength.y, strength.z)) > 0.02)
        lit += mirrors[id.xy].rgb * strength;
    // Metal has no colour of its own to scatter light with: where it is rough, its surroundings
    // are tinted by it instead.
    lit += albedo * metal * soft * saturate(rough * 1.8);
    if (s.bands > 0)
    {
        // How much light the surface got, however dark its colour, cut into steps of stops.
        float3 glow = glows[id.xy].rgb;
        float3 weights = float3(0.2126, 0.7152, 0.0722);
        float light = max(dot(lit - glow, weights), 0) / max(dot(albedo, weights), 0.02);
        if (light > 0)
        {
            float step_of = exp2((floor(log2(light) / s.bands) + 0.5) * s.bands);
            lit = glow + (lit - glow) * (step_of / light);
        }
    }
    if (outlined)
        lit *= lerp(1, 0.03, saturate(s.outline));
    into[id.xy] = float4(through_air(f, s, dome, uv, ray, distance, lit, true), 0);
}
