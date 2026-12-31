// The sky as seen in each direction: the light the air scatters, two layers of cloud, and at
// night a dim blue with the glow of a city low down. One row in eight is made each frame, so a
// moving sun changes the sky without a jump.

#include "common.hlsli"
#include "sky.hlsli"

struct Constants
{
    uint scene;
    uint dome;
    uint first_row;
    uint row_step;
};
ConstantBuffer<Constants> c : register(b0);

static const float PI = 3.14159265;
static const float EARTH = 6360000.0, TOP = 6460000.0, H_RAYLEIGH = 8000.0, H_MIE = 1200.0, BETA_MIE = 21e-6;
static const float3 BETA_RAYLEIGH = float3(5.8e-6, 13.5e-6, 33.1e-6);

float ray_sphere(float3 o, float3 d, float radius)
{
    float b = dot(o, d), c2 = dot(o, o) - radius * radius;
    return -b + sqrt(max(b * b - c2, 0.0));
}

float henyey(float mu, float g)
{
    return (1 - g * g) / (4 * PI * pow(1 + g * g - 2 * g * mu, 1.5));
}

// Light from one far source scattered once on its way to the eye.
float3 atmosphere(float3 d, float3 to_light, float3 power)
{
    float3 origin = float3(0, EARTH + 50, 0);
    d = normalize(float3(d.x, max(d.y, 0.003), d.z));
    float far = ray_sphere(origin, d, TOP), before = 0;
    float2 depth = 0;
    float3 rayleigh = 0, mie = 0;
    for (int i = 0; i < 12; i++)
    {
        float next = far * pow((i + 1) / 12.0, 2.0), step_length = next - before;
        float3 p = origin + d * (before + step_length * 0.5);
        before = next;
        float height = max(length(p) - EARTH, 0.0);
        float2 local = float2(exp(-height / H_RAYLEIGH), exp(-height / H_MIE)) * step_length;
        depth += local;
        float reach = ray_sphere(p, to_light, TOP), seen = 1;
        float2 light_depth = 0;
        for (int j = 0; j < 5; j++)
        {
            float3 q = p + to_light * reach * pow((j + 0.5) / 5.0, 2.0);
            float h = length(q) - EARTH;
            if (h < -2000)
                seen = 0;
            float width = reach * (2 * j + 1) / 25.0;
            light_depth += float2(exp(-max(h, 0.0) / H_RAYLEIGH), exp(-max(h, 0.0) / H_MIE)) * width;
        }
        float3 through = exp(-(BETA_RAYLEIGH * (depth.x + light_depth.x) + BETA_MIE * 1.1 * (depth.y + light_depth.y))) * seen;
        rayleigh += through * local.x;
        mie += through * local.y;
    }
    float mu = dot(d, to_light);
    return power * (rayleigh * BETA_RAYLEIGH * (3.0 / (16 * PI)) * (1 + mu * mu) + mie * BETA_MIE * henyey(mu, 0.76));
}

float lattice(int2 p)
{
    uint h = uint(p.x) * 1597334673u ^ uint(p.y) * 3812015801u;
    h = (h ^ (h >> 16)) * 2246822519u;
    return float((h ^ (h >> 13)) & 0xffffff) / 16777215.0;
}

float noise(float2 p)
{
    int2 i = int2(floor(p));
    float2 t = frac(p);
    t = t * t * (3 - 2 * t);
    return lerp(lerp(lattice(i), lattice(i + int2(1, 0)), t.x), lerp(lattice(i + int2(0, 1)), lattice(i + 1), t.x), t.y);
}

float fbm(float2 p)
{
    float sum = 0, size = 0.5;
    for (int k = 0; k < 5; k++)
    {
        sum += size * noise(p);
        p = p * 2.03 + 17.1;
        size *= 0.5;
    }
    return sum / 0.97;
}

float4 radiance(Scene s, float3 d)
{
    float3 to_light = normalize(s.sun_towards.xyz);
    float strength = dot(s.sun_colour.rgb, float3(0.2126, 0.7152, 0.0722)) / 0.82;
    float night = s.night;
    // By night the light is the moon's, much weaker and bluer than its colour alone says.
    float3 air = atmosphere(d, to_light, lerp(float3(22, 22, 22) * strength, float3(0.6, 0.75, 1.3) * strength, night));
    air += night * (float3(0.0009, 0.0016, 0.0046) + float3(0.040, 0.024, 0.013) * pow(1 - saturate(d.y), 9.0));
    float through = 1;
    // Light scattered once leaves a high sun's horizon green. What is scattered again and again
    // makes it a pale blue, as it is.
    float pale = pow(1 - saturate(d.y * 4), 2.0) * saturate(to_light.y * 2.5) * (1 - night);
    air = lerp(air, dot(air, float3(0.2126, 0.7152, 0.0722)) * float3(0.86, 1.02, 1.24), pale * 0.8);
    // The same fault turns a low sun's sky olive. No part of a real sky is green.
    air.g = min(air.g, lerp(air.r, air.b, 0.5) * 1.06);

    float3 cloud_light = lerp(s.sun_colour.rgb * 1.3, float3(0.02, 0.025, 0.04), night);
    float3 cloud_shade = lerp(float3(0.20, 0.27, 0.40) * saturate(strength + 0.15), float3(0.004, 0.006, 0.012), night);
    float cover = saturate(s.clouds);
    if (d.y > 0.01 && cover > 0)
    {
        // High thin streaks.
        float2 high = d.xz * (7500.0 / (d.y + 0.05)) + float2(s.seconds * 6, -s.seconds * 14);
        float streak = smoothstep(0.62 - cover * 0.25, 0.86, fbm(high / float2(14000, 3500)));
        float amount = streak * 0.5 * saturate((d.y - 0.045) * 8);
        air = lerp(air, cloud_shade + cloud_light * 0.6, amount);
        through *= 1 - amount * 0.6;

        // Heaps lower down, brighter on the side of the sun.
        float2 at = d.xz * (1500.0 / (d.y + 0.05)) + float2(s.seconds * 22, s.seconds * 9);
        float density = smoothstep(0.78 - cover * 0.45, 0.95 - cover * 0.35, fbm(at / 1400));
        if (density > 0)
        {
            float toward_sun = smoothstep(0.78 - cover * 0.45, 0.95 - cover * 0.35, fbm((at + to_light.xz * 220) / 1400));
            float lit = exp(-2.2 * toward_sun) * (1 + 3 * pow(saturate(dot(d, to_light)), 8));
            float3 colour = cloud_shade + cloud_light * lit * (1 - density * 0.35);
            float near = saturate((d.y - 0.045) * 6); // the haze below is clear of them
            air = lerp(air, colour, density * near);
            through *= 1 - density * near;
        }
    }
    return float4(air, through);
}

[numthreads(8, 8, 1)]
void sky(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
    RWTexture2D<float4> dome = ResourceDescriptorHeap[c.dome];
    uint2 size;
    dome.GetDimensions(size.x, size.y);
    uint row = id.y * c.row_step + c.first_row;
    if (id.x >= size.x || row >= size.y)
        return;
    dome[uint2(id.x, row)] = radiance(scenes[0], dome_direction((float2(id.x, row) + 0.5) / float2(size)));
}
