// Spike 9: everything in one frame. Visibility by mesh shaders, then lighting by
// ray queries: sharp direct light, soft light at half resolution, denoised.

struct Frame
{
    float4 eye, right, up, forward;                  // right/up scaled by the field of view
    float4 prevEye, prevRight, prevUp, prevForward;
    float4 planes[5];
    float4 sunDir, sunColor;                         // sunDir.w: 0 night, 1 sunset, 2 day
    uint width, height, frameIndex, flags;           // flags 2 = history is usable
    float gridMin, gridCell; uint gridDim, hizLevels;
    float time, nearPlane, exposure, pad;
    uint4 hiz[14];                                   // offset, width, height
    float4 jitter;                                   // subpixel offset now (xy) and last frame (zw), pixels
    uint4 outSize;                                   // width, height of the finished picture
};
struct Constants { uint a, b, c, d; };

struct Instance
{
    row_major float3x4 world;
    row_major float3x4 prevWorld;
    uint buffer, vertexAt, indexAt, materialAt;
    uint meshletAt, meshletVertexAt, meshletTriangleAt, meshletCount;
    float4 bounds;                                   // sphere in local space
    uint tint, pad0, pad1, pad2;
};
struct Meshlet { float3 centre; float radius; uint vertexFirst, triangleFirst, vertexCount, triangleCount; };
struct Light { float3 pos; float radius; float3 color; float pad; };
struct Packed { float3 pos; float depth; float2 prevPix; uint normal; uint material; uint albedo; uint emissive; uint valid; uint pad; };

ConstantBuffer<Frame> f : register(b0);
ConstantBuffer<Constants> pc : register(b1);
SamplerState linearWrap : register(s0);

RaytracingAccelerationStructure scene : register(t0);
StructuredBuffer<Instance> instances : register(t1);
StructuredBuffer<uint2> work : register(t2);         // (instance, meshlet) to draw
StructuredBuffer<Light> lights : register(t3);
StructuredBuffer<uint2> cells : register(t4);        // offset, count
StructuredBuffer<uint> cellLights : register(t5);
struct Bone { row_major float3x4 m; }; // row_major is ignored directly on the buffer type
StructuredBuffer<Bone> bones : register(t6);

RWStructuredBuffer<Packed> gCur : register(u0);
RWStructuredBuffer<Packed> gPrev : register(u1);
RWStructuredBuffer<float4> noisy : register(u2);
RWStructuredBuffer<float4> histCur : register(u3);
RWStructuredBuffer<float4> histPrev : register(u4);
RWStructuredBuffer<float4> filterA : register(u5);
RWStructuredBuffer<float4> filterB : register(u6);
RWStructuredBuffer<uint> output : register(u7);
RWStructuredBuffer<float4> guide : register(u8);
RWStructuredBuffer<float4> sharp : register(u9);
RWStructuredBuffer<float4> guideHalf : register(u10);
RWStructuredBuffer<float> hiz : register(u11);
RWStructuredBuffer<float4> shadowRaw : register(u12);
RWStructuredBuffer<float4> shadowCur : register(u13);
RWStructuredBuffer<float4> shadowPrev : register(u14);
RWStructuredBuffer<float4> shadowOut : register(u15);
RWStructuredBuffer<float4> hdr : register(u16);
RWStructuredBuffer<float4> taaCur : register(u17);
RWStructuredBuffer<float4> taaPrev : register(u18);

// Fixed slots of the descriptor heap.
#define VISIBILITY_SRV 0
#define DEPTH_SRV 1
#define TEXTURES_SRV 2
#define SKY_UAV 3
#define SKY_SRV 4
#define NOISE_SRV 5
#define MATERIALS_SRV 6
#define STATS_UAV 7
#define BLOOM_UAV 8
#define SKY_WIDTH 1536
#define SKY_HEIGHT 512

static const float PI = 3.14159265;

uint pcg(inout uint state)
{
    state = state * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}
float rnd(inout uint state) { return (pcg(state) >> 8) * (1.0 / 16777216.0); }
uint seedFor(uint2 p, uint salt) { uint s = p.x * 1973u + p.y * 9277u + f.frameIndex * 26699u + salt * 104729u; pcg(s); return s; }
float luminance(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }
float hash21(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
uint pixelIndex(uint2 p) { return ((p.y >> 3) * (f.width >> 3) + (p.x >> 3)) * 64 + (p.y & 7) * 8 + (p.x & 7); }
uint packNormal(float3 n) { uint3 q = uint3(saturate(n * 0.5 + 0.5) * 1023.0 + 0.5); return q.x | (q.y << 10) | (q.z << 20) | 0x40000000u; }
float3 unpackNormal(uint v) { return float3(v & 1023, (v >> 10) & 1023, (v >> 20) & 1023) / 1023.0 * 2.0 - 1.0; }
uint packColor(float3 c) { uint3 q = uint3(sqrt(saturate(c)) * 1023.0 + 0.5); return q.x | (q.y << 10) | (q.z << 20); }
float3 unpackColor(uint v) { float3 c = float3(v & 1023, (v >> 10) & 1023, (v >> 20) & 1023) / 1023.0; return c * c; }

float noise2(float2 p)
{
    float2 i = floor(p), t = frac(p);
    t = t * t * (3 - 2 * t);
    return lerp(lerp(hash21(i), hash21(i + float2(1, 0)), t.x), lerp(hash21(i + float2(0, 1)), hash21(i + 1), t.x), t.y);
}

// ---- Sky: atmosphere and clouds are drawn into a dome, a few rows each frame ----

static const float EARTH = 6360000.0, TOP = 6460000.0, H_RAYLEIGH = 8000.0, H_MIE = 1200.0, BETA_MIE = 21e-6;
static const float3 BETA_RAYLEIGH = float3(5.8e-6, 13.5e-6, 33.1e-6);
static const float3 BETA_OZONE = float3(0.65e-6, 1.88e-6, 0.085e-6);

float raySphere(float3 o, float3 d, float radius)
{
    float b = dot(o, d), c = dot(o, o) - radius * radius;
    return -b + sqrt(max(b * b - c, 0.0));
}
float henyey(float mu, float g) { return (1 - g * g) / (4 * PI * pow(1 + g * g - 2 * g * mu, 1.5)); }

// Single scattering of one distant light through the air.
float3 atmosphere(float3 d, float3 toLight, float3 power)
{
    float3 origin = float3(0, EARTH + 50, 0);
    d = normalize(float3(d.x, max(d.y, 0.003), d.z));
    float far = raySphere(origin, d, TOP), before = 0;
    float2 depth = 0;
    float ozone = 0;
    float3 rayleigh = 0, mie = 0;
    for (int i = 0; i < 16; i++)
    {
        float next = far * pow((i + 1) / 16.0, 2.0), step = next - before;
        float3 p = origin + d * (before + step * 0.5);
        before = next;
        float height = max(length(p) - EARTH, 0.0);
        float2 local = float2(exp(-height / H_RAYLEIGH), exp(-height / H_MIE)) * step;
        depth += local;
        ozone += saturate(1 - abs(height - 25000.0) / 15000.0) * step;
        float reach = raySphere(p, toLight, TOP), seen = 1;
        float2 lightDepth = 0;
        float lightOzone = 0;
        for (int j = 0; j < 6; j++)
        {
            float3 q = p + toLight * reach * pow((j + 0.5) / 6.0, 2.0);
            float h = length(q) - EARTH;
            if (h < -2000) seen = 0;
            float width = reach * (2 * j + 1) / 36.0;
            lightDepth += float2(exp(-max(h, 0.0) / H_RAYLEIGH), exp(-max(h, 0.0) / H_MIE)) * width;
            lightOzone += saturate(1 - abs(h - 25000.0) / 15000.0) * width;
        }
        float3 through = exp(-(BETA_RAYLEIGH * (depth.x + lightDepth.x) + BETA_MIE * 1.1 * (depth.y + lightDepth.y) + BETA_OZONE * (ozone + lightOzone))) * seen;
        rayleigh += through * local.x;
        mie += through * local.y;
    }
    float mu = dot(d, toLight);
    return power * (rayleigh * BETA_RAYLEIGH * (3.0 / (16 * PI)) * (1 + mu * mu) + mie * BETA_MIE * henyey(mu, 0.76));
}

float cloudDensity(float3 p, bool fine)
{
    Texture3D<float2> noise = ResourceDescriptorHeap[NOISE_SRV];
    float h = (p.y - 900.0) / 1100.0;
    if (h <= 0 || h >= 1) return 0;
    float3 wind = float3(f.time * 22.0, 0, f.time * 9.0);
    float3 q = p + wind;
    float weather = noise.SampleLevel(linearWrap, float3(q.xz / 11000.0, 0.21), 0).r;
    float coverage = saturate(0.30 + (weather - 0.5) * 1.5);
    float profile = saturate(h / 0.12) * saturate((1 - h) / 0.55);
    float base = noise.SampleLevel(linearWrap, q / 2900.0, 0).r * profile;
    float density = saturate((base - (1 - coverage)) / max(coverage, 0.05));
    if (density > 0 && fine)
    {
        // Small detail drifts upward through the cloud, so shapes change as they move.
        float detail = noise.SampleLevel(linearWrap, (q - float3(0, f.time * 6.0, 0)) / 620.0, 0).g;
        density = saturate(density - (1 - density) * detail * 0.55);
    }
    return density;
}

// rgb: light reaching the eye from that direction; a: how much of sun, moon and stars gets through.
float4 skyRadiance(float3 d)
{
    float when = f.sunDir.w;
    bool night = when < 0.5;
    float3 toLight = f.sunDir.xyz;
    float3 air;
    if (night)
    {
        air = atmosphere(d, toLight, float3(0.045, 0.058, 0.10)) + float3(0.0009, 0.0016, 0.0046);
        air += float3(0.055, 0.032, 0.018) * pow(1 - saturate(d.y), 9.0); // the city's glow
    }
    else air = atmosphere(d, toLight, when < 1.5 ? float3(20, 19, 18) : float3(21, 21, 21));
    float through = 1;

    // High thin cloud.
    if (d.y > 0.02)
    {
        Texture3D<float2> noise = ResourceDescriptorHeap[NOISE_SRV];
        float3 p = f.eye.xyz + d * ((7500.0 - f.eye.y) / d.y);
        float2 q = p.xz + float2(f.time * 6.0, -f.time * 14.0);
        float streak = noise.SampleLevel(linearWrap, float3(q.x / 26000.0, q.y / 6500.0, 0.6), 0).r * 0.65
                     + noise.SampleLevel(linearWrap, float3(q.x / 7000.0, q.y / 2100.0, 0.35), 0).r * 0.35;
        float amount = smoothstep(0.52, 0.80, streak) * 0.55 * saturate(d.y * 8.0);
        float3 tone = night ? float3(0.006, 0.008, 0.015) : when < 1.5 ? float3(1.25, 0.52, 0.30) : float3(0.85, 0.88, 0.95);
        air = lerp(air, tone, amount);
        through *= 1 - amount * 0.6;
    }

    // Cumulus: march through the layer between 900 and 2000 metres.
    if (d.y > 0.015)
    {
        float t0 = (900.0 - f.eye.y) / d.y, t1 = (2000.0 - f.eye.y) / d.y;
        if (t0 < 40000.0)
        {
            const int STEPS = 48;
            float step = min(t1 - t0, 5000.0) / STEPS;
            float t = t0 + step * frac(dot(d, float3(419.2, 371.9, 733.1)));
            float mu = dot(d, toLight), phase = (henyey(mu, 0.55) * 0.55 + henyey(mu, -0.15) * 0.45) * 4 * PI;
            float3 lit = night ? float3(0.008, 0.011, 0.021) : when < 1.5 ? float3(2.6, 1.15, 0.42) : float3(1.25, 1.18, 1.08);
            float3 ambient = night ? float3(0.0018, 0.0026, 0.0056) : when < 1.5 ? float3(0.20, 0.17, 0.27) : float3(0.36, 0.48, 0.70);
            float3 gathered = 0;
            float clear = 1;
            for (int i = 0; i < STEPS && clear > 0.02; i++, t += step)
            {
                float3 p = f.eye.xyz + d * t;
                float density = cloudDensity(p, true);
                if (density <= 0) continue;
                float shade = 0;
                for (int j = 1; j <= 4; j++) shade += cloudDensity(p + toLight * (j * j * 45.0), false) * (90.0 * j - 45.0);
                shade *= 0.011;
                float sunlight = max(exp(-shade), 0.55 * exp(-shade * 0.2));
                float h = saturate((p.y - 900.0) / 1100.0);
                float3 colour = lit * sunlight * phase * 0.85 + ambient * (0.55 + 0.7 * h);
                if (night) colour += float3(0.014, 0.009, 0.006) * (1 - h); // lit from the streets below
                float keep = exp(-density * 0.011 * step);
                gathered += clear * (1 - keep) * colour;
                clear *= keep;
            }
            float near = exp(-t0 / 22000.0); // distant clouds fade into the haze
            float cover = 1 - clear;
            air = air * (1 - cover * near) + gathered * near;
            through *= 1 - cover * near;
        }
    }
    return float4(air, through);
}

float3 domeDirection(float2 uv)
{
    float y = uv.y * uv.y, r = sqrt(max(1 - y * y, 0.0)), a = (uv.x - 0.5) * 2 * PI;
    return float3(cos(a) * r, y, sin(a) * r);
}

[numthreads(8, 8, 1)]
void skyUpdate(uint3 id : SV_DispatchThreadID)
{
    uint row = id.y * 8 + pc.a; // one row in eight per frame
    if (id.x >= SKY_WIDTH || row >= SKY_HEIGHT) return;
    RWTexture2D<float4> dome = ResourceDescriptorHeap[SKY_UAV];
    dome[uint2(id.x, row)] = skyRadiance(domeDirection((float2(id.x, row) + 0.5) / float2(SKY_WIDTH, SKY_HEIGHT)));
}

float3 hash33(float3 p)
{
    p = frac(p * float3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return frac((p.xxy + p.yxx) * p.zyx);
}

float3 sky(float3 d, bool detail)
{
    Texture2D<float4> dome = ResourceDescriptorHeap[SKY_SRV];
    float2 uv = float2(atan2(d.z, d.x) / (2 * PI) + 0.5, sqrt(saturate(d.y)));
    uv.y = clamp(uv.y, 0.5 / SKY_HEIGHT, 1 - 0.5 / SKY_HEIGHT);
    float4 seen = dome.SampleLevel(linearWrap, uv, 0);
    float3 c = seen.rgb;
    if (!detail || d.y < -0.01) return c;
    float3 toLight = f.sunDir.xyz;
    float angle = acos(clamp(dot(d, toLight), -1.0, 1.0));
    if (f.sunDir.w > 0.5)
        return c + f.sunColor.rgb * 14.0 * smoothstep(0.0085, 0.0065, angle) * seen.a;

    // Stars.
    float3 cell = floor(d * 230.0), h = hash33(cell);
    if (h.x > 0.982)
    {
        float3 star = normalize(cell + 0.5 + (hash33(cell + 17.0) - 0.5) * 0.6);
        float distance = length(star - d) * 230.0;
        float twinkle = 0.8 + 0.2 * sin(f.time * (2.0 + 5.0 * h.y) + h.z * 40.0);
        c += lerp(float3(0.75, 0.84, 1.0), float3(1.0, 0.86, 0.68), h.y) * (smoothstep(0.34, 0.05, distance) * pow((h.x - 0.982) / 0.018, 2.0) * 0.9 + 0.0)
           * twinkle * seen.a * saturate(d.y * 5.0);
    }
    // The moon, with darker seas and a soft halo.
    const float radius = 0.021;
    c += float3(0.020, 0.026, 0.045) * exp(-angle * 22.0) * seen.a;
    if (angle < radius * 1.1)
    {
        float3 right = normalize(cross(float3(0, 1, 0), toLight)), up = cross(toLight, right);
        float2 m = float2(dot(d, right), dot(d, up)) / radius;
        float inside = smoothstep(1.0, 0.95, length(m));
        float3 n = float3(m, sqrt(max(1 - dot(m, m), 0.0)));
        float shade = saturate(dot(n, normalize(float3(0.55, 0.25, 0.8))) * 1.6);
        float marks = noise2(m * 2.3 + 11.0) * 0.6 + noise2(m * 6.0) * 0.3 + noise2(m * 15.0) * 0.1;
        float3 face = float3(0.34, 0.33, 0.30) * (0.5 + 0.8 * smoothstep(0.25, 0.75, marks)) * (0.04 + shade);
        c = lerp(c, face, inside * seen.a);
    }
    return c;
}

// The colour of the light behind a window: mostly warm lamps, some neutral, a few blue screens.
float3 lampColour(float h)
{
    if (h < 0.45) return lerp(float3(1.0, 0.57, 0.26), float3(1.0, 0.72, 0.45), h / 0.45); // about 2700 to 3200 K
    if (h < 0.80) return lerp(float3(1.0, 0.78, 0.56), float3(1.0, 0.90, 0.78), (h - 0.45) / 0.35);
    return lerp(float3(0.82, 0.90, 1.0), float3(0.55, 0.70, 1.0), (h - 0.80) / 0.20);
}

// What far things fade into.
float3 horizonHaze(float3 d) { return sky(normalize(float3(d.x, 0.025, d.z)), false); }

// Waves on open water: a few swells plus fine chop, calmer with distance so they do not shimmer.
float3 waterNormal(float2 p, float distance)
{
    static const float4 waves[5] = { float4(0.95, 0.31, 0.21, 0.19), float4(0.71, -0.70, 0.47, 0.075), float4(0.99, -0.12, 0.93, 0.032),
                                     float4(0.36, 0.93, 1.9, 0.014), float4(-0.62, 0.78, 3.7, 0.006) };
    float2 slope = 0;
    for (int i = 0; i < 5; i++)
    {
        float k = waves[i].z, fade = saturate(1.6 - distance * k * 0.004);
        float phase = dot(waves[i].xy, p) * k + f.time * sqrt(9.81 * k) + 4.0 * noise2(p * k * 0.13);
        slope += waves[i].xy * cos(phase) * waves[i].w * k * fade;
    }
    return normalize(float3(-slope.x, 1, -slope.y));
}

// ---- Geometry and materials ----

struct Triangle { float3 a, b, c; float2 ta, tb, tc; uint material; };

Triangle fetch(Instance o, uint primitive)
{
    ByteAddressBuffer data = ResourceDescriptorHeap[NonUniformResourceIndex(o.buffer)];
    uint3 i = data.Load3(o.indexAt + primitive * 12);
    Triangle t;
    float4x3 m = transpose(o.world);
    t.a = mul(o.world, float4(asfloat(data.Load3(o.vertexAt + i.x * 20)), 1));
    t.b = mul(o.world, float4(asfloat(data.Load3(o.vertexAt + i.y * 20)), 1));
    t.c = mul(o.world, float4(asfloat(data.Load3(o.vertexAt + i.z * 20)), 1));
    t.ta = asfloat(data.Load2(o.vertexAt + i.x * 20 + 12));
    t.tb = asfloat(data.Load2(o.vertexAt + i.y * 20 + 12));
    t.tc = asfloat(data.Load2(o.vertexAt + i.z * 20 + 12));
    t.material = data.Load(o.materialAt + primitive * 4);
    return t;
}

// Barycentrics of where a ray meets the plane of a triangle.
float3 barycentrics(Triangle t, float3 origin, float3 dir, out float distance)
{
    float3 e1 = t.b - t.a, e2 = t.c - t.a, p = cross(dir, e2), s = origin - t.a, q = cross(s, e1);
    float inv = 1.0 / dot(e1, p);
    float u = dot(s, p) * inv, v = dot(dir, q) * inv;
    distance = dot(e2, q) * inv;
    return float3(1 - u - v, u, v);
}

// Surface texture: a brightness pattern of 1 = unchanged, from a texture array with mips.
float3 pattern(float2 uvMetres, float layer, float metresPerRepeat, float footprint)
{
    Texture2DArray<float4> textures = ResourceDescriptorHeap[TEXTURES_SRV];
    float lod = log2(max(footprint / metresPerRepeat * 1024.0, 1.0));
    return textures.SampleLevel(linearWrap, float3(uvMetres / metresPerRepeat, layer), lod).rgb * 2.0;
}

struct Look { float3 albedo, emissive; float reflectivity, roughness, metal, ao; float3 normal; };

// Textured surfaces. The list and its order match SURFACES in fetch_assets.py; the models'
// own materials follow.
struct Surface { uint colour, normal, arm, flags; float metres; uint size, pad0, pad1; };
#define PLASTER 0
#define PAINTED 1
#define CONCRETE 2
#define BRICK 3
#define ASPHALT 4
#define PAVEMENT 5
#define SAND 6
#define GRASS 7
#define ROOF 8
#define METAL 9
#define PLANKS 10
#define NONE 0xffffffff

static bool wantFeedback = false; // only what the camera sees asks for sharper textures
// For what the camera sees: how far one pixel step moves across the surface, in metres and
// in the mesh's texture coordinates. Exact, so textures stay sharp at shallow angles.
static float3 stepX = 0, stepY = 0;
static float2 uvStepX = 0, uvStepY = 0;

// uv and footprint are in repeats of the texture. T and B point along +u and +v.
void useSurface(inout Look o, uint index, float2 uv, float2 dx, float2 dy, float3 T, float3 B, float3 n, float3 tint)
{
    StructuredBuffer<Surface> surfaces = ResourceDescriptorHeap[MATERIALS_SRV];
    Surface s = surfaces[index];
    // Gradients, so the right mip is picked whichever resolution is loaded just now.
    o.albedo = tint;
    if (s.colour != NONE)
    {
        Texture2D<float4> colour = ResourceDescriptorHeap[NonUniformResourceIndex(s.colour)];
        o.albedo *= colour.SampleGrad(linearWrap, uv, dx, dy).rgb;
    }
    if (s.normal != NONE)
    {
        Texture2D<float4> normals = ResourceDescriptorHeap[NonUniformResourceIndex(s.normal)];
        float2 xy = normals.SampleGrad(linearWrap, uv, dx, dy).rg * 2 - 1;
        if ((s.flags & 1) != 0) xy.y = -xy.y; // OpenGL-style map, as glTF uses
        o.normal = normalize(T * xy.x + B * xy.y + n * sqrt(saturate(1 - dot(xy, xy))));
    }
    if (s.arm != NONE)
    {
        Texture2D<float4> arm = ResourceDescriptorHeap[NonUniformResourceIndex(s.arm)];
        float3 v = arm.SampleGrad(linearWrap, uv, dx, dy).rgb;
        o.ao = v.r; o.roughness = v.g; o.metal = v.b;
    }
    if (wantFeedback)
    {
        RWByteAddressBuffer stats = ResourceDescriptorHeap[STATS_UAV];
        float a = length(dx), b = length(dy);
        stats.InterlockedMin(16 + index * 4, uint(max(log2(max(min(a, b), max(a, b) / 16) * s.size), 0.0)));
    }
}

// How much of a pixel, `width` cells wide, lies in lo..hi of a pattern repeating every cell.
float pulse(float x, float lo, float hi, float width)
{
    width = max(width, 1e-4);
    float a = x - 0.5 * width, b = x + 0.5 * width;
    float upper = floor(b) * (hi - lo) + clamp(frac(b) - lo, 0.0, hi - lo);
    float lower = floor(a) * (hi - lo) + clamp(frac(a) - lo, 0.0, hi - lo);
    return saturate((upper - lower) / width);
}

Look material(Triangle tri, uint word, uint tint, float2 uv, float3 pos, float footprint, float3 n)
{
    Look o; o.albedo = 0.3; o.emissive = 0; o.reflectivity = 0; o.roughness = 0.8; o.metal = 0; o.ao = 1; o.normal = n;
    // Flat projection along the face, for surfaces without coordinates of their own.
    bool level = abs(n.y) > 0.7;
    float3 T = level ? normalize(float3(1, 0, 0) - n * n.x) : normalize(cross(float3(0, 1, 0), n));
    float3 B = level ? normalize(float3(0, 0, 1) - n * n.z) : float3(0, -1, 0);
    float2 plane = level ? pos.xz : float2(dot(pos, T), -pos.y);
    float2 planeX = wantFeedback ? float2(dot(stepX, T), dot(stepX, B)) : float2(footprint, 0);
    float2 planeY = wantFeedback ? float2(dot(stepY, T), dot(stepY, B)) : float2(0, footprint);
    #define USE(index, metres, tint) useSurface(o, index, plane / (metres), planeX / (metres), planeY / (metres), T, B, n, tint)
    uint kind = word & 255, variant = (word >> 8) ^ tint;
    if (kind == 25) // the shore: uv holds the distance into the sea and into the beach
        kind = uv.x > 0 ? 18 : uv.y > 0 || uv.x > -5 ? 20 : 0;
    float night = f.sunDir.w < 0.5 ? 1 : f.sunDir.w < 1.5 ? 0.6 : 0;
    float r = hash21(float2(variant & 1023, variant >> 10));
    static const float3 walls[8] = { float3(0.72, 0.70, 0.64), float3(0.66, 0.58, 0.44), float3(0.80, 0.78, 0.74), float3(0.60, 0.42, 0.36),
                                     float3(0.56, 0.55, 0.52), float3(0.70, 0.55, 0.28), float3(0.74, 0.73, 0.70), float3(0.52, 0.47, 0.40) };
    if (kind == 27) USE(PLASTER, 2.0, walls[variant & 7] * 1.35); // painted walls of the lived-in building
    else if (kind == 26) // a downloaded model: its own texture coordinates
    {
        float3 e1 = tri.b - tri.a, e2 = tri.c - tri.a;
        float2 d1 = tri.tb - tri.ta, d2 = tri.tc - tri.ta;
        float det = d1.x * d2.y - d2.x * d1.y;
        float3 along = (e1 * d2.y - e2 * d1.y) / (abs(det) > 1e-9 ? det : 1);
        float3 down = (e2 * d1.x - e1 * d2.x) / (abs(det) > 1e-9 ? det : 1);
        along = normalize(along - n * dot(n, along) + 1e-6);
        down = normalize(down - n * dot(n, down) + 1e-6);
        float density = sqrt(abs(det) / max(length(cross(e1, e2)), 1e-9)); // uv per metre
        float2 dx = wantFeedback ? uvStepX : float2(footprint * density, 0), dy = wantFeedback ? uvStepY : float2(0, footprint * density);
        useSurface(o, word >> 8, uv, dx, dy, along, down, n, 1);
    }
    else if (kind == 0) USE(PAVEMENT, 3.0, 0.75);
    else if (kind == 1) // asphalt with lane markings; u across the road, v along it
    {
        float half = (word >> 8) / 20.0;
        USE(ASPHALT, 3.0, 1.0);
        float dash = step(frac(uv.y / 6.0), 0.55) * step(abs(uv.x), 0.09);
        float edge = step(abs(abs(uv.x) - (half - 0.35)), 0.07);
        o.albedo = lerp(o.albedo, 0.55, saturate(dash + edge) * saturate(0.3 / max(footprint, 0.001)));
    }
    else if (kind == 2) USE(PAVEMENT, 2.0, float3(1.0, 0.86, 0.8));
    else if (kind == 16) USE(ASPHALT, 3.0, float3(0.8, 2.4, 1.4));
    else if (kind == 3) // low blocks: plaster, window rows, some with balcony bands
    {
        uint pick = variant & 7;
        if (pick == 3) USE(BRICK, 1.6, 1.0);
        else if (pick == 1 || pick == 5) USE(PAINTED, 2.5, walls[pick] * 1.5);
        else USE(PLASTER, 2.0, walls[pick] * 1.35);
        float3 wall = o.albedo;
        float2 cell = float2(uv.x / 2.9, uv.y / 3.2), in_ = frac(cell);
        bool band = (variant & 8) != 0;
        // Each edge is blended over the pixel's width, so distant windows do not shimmer.
        float2 width = footprint / float2(2.9, 3.2);
        float window = band ? pulse(cell.x, 0.06, 1.0, width.x) * pulse(cell.y, 0.42, 0.80, width.y)
                            : pulse(cell.x, 0.24, 0.74, width.x) * pulse(cell.y, 0.34, 0.80, width.y);
        window *= saturate((uv.y - 0.6) / max(footprint, 1e-4) + 0.5);
        if (band) wall *= 1.0 + 0.12 * pulse(cell.y, 0.0, 0.16, width.y);
        wall *= 1.0 - 0.4 * pulse(cell.y, 0.0, 0.04, width.y);
        o.albedo = wall;
        if (window > 0)
        {
            float lit = hash21(floor(cell) + variant % 97);
            float frame = saturate(pulse(cell.x, 0.0, 0.28, width.x) + pulse(cell.x, 0.485, 0.515, width.x));
            float glass = window * (1 - frame);
            o.albedo = lerp(wall, lerp(float3(0.03, 0.045, 0.06), float3(0.35, 0.34, 0.32), frame), window);
            o.reflectivity = 0.25 * glass;
            o.roughness = lerp(o.roughness, lerp(0.04, 0.45, frame), window); o.metal *= 1 - window; o.ao = lerp(o.ao, 1, window);
            o.normal = normalize(lerp(o.normal, n, window));
            if (lit < 0.3 * night)
            {
                float2 own = floor(cell) + float2(variant % 89, variant % 71);
                float level = hash21(own + 31.7);
                o.emissive = glass * lampColour(hash21(own + 5.3)) * (0.035 + 0.40 * level * level);
            }
        }
        o.albedo = lerp(wall * 0.55, o.albedo, saturate((uv.y - 0.6) / max(footprint, 1e-4) + 0.5));
    }
    else if (kind == 4) // towers: curtain wall
    {
        float2 cell = float2(uv.x / 1.5, uv.y / 3.6), in_ = frac(cell);
        float glass = pulse(cell.x, 0.14, 1.0, footprint / 1.5) * pulse(cell.y, 0.10, 0.92, footprint / 3.6);
        float3 metal = (variant & 1) != 0 ? float3(0.68, 0.70, 0.72) : float3(0.22, 0.25, 0.30);
        USE(METAL, 1.5, metal * 2.0); o.metal = 0.8;
        o.albedo = lerp(o.albedo, float3(0.015, 0.03, 0.05), glass);
        o.roughness = lerp(o.roughness, 0.03, glass); o.metal *= 1 - glass; o.ao = lerp(o.ao, 1, glass);
        o.normal = normalize(lerp(o.normal, n, glass));
        o.reflectivity = 0.55 * glass;
        float lit = hash21(floor(cell * float2(0.25, 1)) + variant % 89);
        if (lit < 0.35 * night)
        {
            float2 own = floor(cell * float2(0.25, 1)) + float2(variant % 83, variant % 67);
            float level = hash21(own + 31.7);
            // Offices: whiter than homes.
            o.emissive = glass * lampColour(0.3 + 0.7 * hash21(own + 5.3)) * (0.025 + 0.32 * level * level);
        }
    }
    else if (kind == 5) USE(CONCRETE, 2.5, lerp(0.9, 1.25, r));
    else if (kind == 6) { USE(METAL, 1.5, 2.2); o.metal = 0.5; }                                      // water tank
    else if (kind == 7) { float2 in_ = frac(uv * float2(6, 4)); o.albedo = in_.x < 0.05 || in_.y < 0.07 ? float3(0.3, 0.3, 0.32) : float3(0.02, 0.03, 0.09); o.reflectivity = 0.2; o.roughness = 0.12; }
    else if (kind == 8) USE(PLANKS, 1.2, 0.6);                                                       // trunk
    else if (kind == 9) o.albedo = lerp(float3(0.05, 0.12, 0.03), float3(0.12, 0.22, 0.05), frac((tint & 255) / 37.0)) * pattern(pos.xz + pos.y, 5, 2, footprint);
    else if (kind == 10) // car paint
    {
        static const float3 paint[6] = { float3(0.75, 0.76, 0.78), float3(0.03, 0.03, 0.035), float3(0.55, 0.04, 0.03), float3(0.04, 0.12, 0.45), float3(0.45, 0.46, 0.5), float3(0.8, 0.55, 0.03) };
        o.albedo = paint[tint % 6];
        o.roughness = 0.22; o.metal = 0.35;
    }
    else if (kind == 11) o.albedo = lerp(float3(0.55, 0.34, 0.24), float3(0.22, 0.12, 0.08), frac(tint / 7.0)); // skin
    else if (kind == 12) // clothes
    {
        float3 h = float3(hash21(float2(tint, variant & 7)), hash21(float2(tint, 3 + (variant & 7))), hash21(float2(tint, 9)));
        o.albedo = 0.04 + 0.55 * h * h;
    }
    else if (kind == 13) o.albedo = 0.06;                                                            // tyres, bike metal
    else if (kind == 14) USE(PLANKS, 1.8, 1.0);                                                      // crate
    else if (kind == 15) { o.albedo = 0.1; o.emissive = night > 0 ? float3(1.0, 0.95, 0.8) : 0.3; }   // headlight
    else if (kind == 17) { o.albedo = 0.1; o.emissive = night > 0 ? float3(0.8, 0.02, 0.01) : float3(0.15, 0, 0); }
    else if (kind == 18) { o.albedo = float3(0.006, 0.035, 0.045); o.reflectivity = 1.0; o.roughness = 0.02; } // sea
    else if (kind == 28) // sea beside a breakwater: uv holds the distance out from the wall and along it
    {
        float run = 0.75 + 0.45 * sin(f.time * 1.6 + noise2(float2(uv.y * 0.11, 0.5)) * 9.0); // swells and falls back
        float churn = noise2(pos.xz * 1.3 + f.time * 0.5) * 0.65 + noise2(pos.xz * 4.1 - f.time * 0.9) * 0.35;
        float foam = saturate((run + 0.35 - uv.x) / 0.9) * smoothstep(0.34, 0.62, churn);
        o.albedo = lerp(float3(0.006, 0.035, 0.045), 0.8, foam);
        o.reflectivity = 1 - foam;
        o.roughness = lerp(0.02, 0.9, foam);
    }
    else if (kind == 19) USE(CONCRETE, 3.0, 1.1);                                                    // rock
    else if (kind == 20) // sand, dark where the water has just been, with surf on the edge
    {
        USE(SAND, 2.5, 1.2);
        if ((word & 255) == 25)
        {
            float run = 1.1 + 0.9 * sin(f.time * 1.1 + noise2(pos.xz * 0.08) * 9.0); // the surf runs up and back
            float dry = saturate((-uv.x - run) / 1.5);
            o.albedo *= lerp(0.55, 1.0, dry);
            o.roughness = lerp(0.15, o.roughness, dry); // wet sand shines
            float foam = saturate(1 - abs(-uv.x - run * 0.8) / 0.55) * smoothstep(0.35, 0.75, noise2(pos.xz * 1.7 + f.time * 0.6));
            o.albedo = lerp(o.albedo, 0.85, foam);
        }
    }
    else if (kind == 21) USE(PLANKS, 1.8, 1.0);                                                      // pier deck
    else if (kind == 22) o.albedo = (tint % 4) == 0 ? float3(0.06, 0.12, 0.35) : float3(0.82, 0.82, 0.80); // hull
    else if (kind == 23) o.albedo = float3(0.85, 0.84, 0.78);                                            // sail, mast
    else if (kind == 24)
    {
        static const float3 cloth[5] = { float3(0.75, 0.08, 0.05), float3(0.05, 0.22, 0.65), float3(0.85, 0.62, 0.05), float3(0.06, 0.45, 0.30), float3(0.8, 0.8, 0.78) };
        o.albedo = cloth[tint % 5];
    }
    #undef USE
    return o;
}

struct Hit { bool valid; float t; float3 pos, normal; Look look; };

Hit trace(float3 origin, float3 dir, float tmax, float spread)
{
    RayDesc ray; ray.Origin = origin; ray.Direction = dir; ray.TMin = 0.02; ray.TMax = tmax;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0xff, ray);
    while (q.Proceed()) {}
    Hit h = (Hit)0;
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return h;
    h.valid = true;
    h.t = q.CommittedRayT();
    h.pos = origin + dir * h.t;
    Instance o = instances[q.CommittedInstanceID()];
    Triangle t = fetch(o, q.CommittedPrimitiveIndex());
    float2 b = q.CommittedTriangleBarycentrics();
    float2 uv = t.ta * (1 - b.x - b.y) + t.tb * b.x + t.tc * b.y;
    h.normal = normalize(cross(t.b - t.a, t.c - t.a));
    if (dot(h.normal, dir) > 0) h.normal = -h.normal;
    h.look = material(t, t.material, o.tint, uv, h.pos, max(h.t * spread, 0.02), h.normal);
    return h;
}

bool visible(float3 origin, float3 dir, float tmax)
{
    RayDesc ray; ray.Origin = origin; ray.Direction = dir; ray.TMin = 0.02; ray.TMax = tmax;
    RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0x01, ray);
    while (q.Proceed()) {}
    return q.CommittedStatus() == COMMITTED_NOTHING;
}
// Was this point on screen last frame? Then its finished light can be reused, bounces and all.
bool onScreen(float3 p, out float3 radiance)
{
    radiance = 0;
    if ((f.flags & 2) == 0) return false;
    float3 d = p - f.prevEye.xyz;
    float z = dot(d, f.prevForward.xyz);
    if (z <= 0.1) return false;
    float2 uv = float2(dot(d, f.prevRight.xyz) / dot(f.prevRight.xyz, f.prevRight.xyz),
                       -dot(d, f.prevUp.xyz) / dot(f.prevUp.xyz, f.prevUp.xyz)) / z;
    int2 q = int2(floor((uv * 0.5 + 0.5) * float2(f.width, f.height) + f.jitter.zw));
    if (any(q < 0) || q.x >= int(f.width) || q.y >= int(f.height)) return false;
    Packed old = gPrev[pixelIndex(q)];
    if (old.valid == 0 || length(old.pos - p) > 0.02 * old.depth + 0.25) return false;
    radiance = min(hdr[pixelIndex(q)].rgb, 8.0);
    return true;
}

// GGX: the sheen a surface of this roughness sends from direction l toward v.
float3 glossy(float3 n, float3 v, float3 l, float rough, float3 f0)
{
    float3 h = normalize(v + l);
    float a = max(rough * rough, 0.025), a2 = a * a;
    float ndh = saturate(dot(n, h)), ndv = max(dot(n, v), 0.02), ndl = max(dot(n, l), 0.02), vdh = saturate(dot(v, h));
    float k = ndh * ndh * (a2 - 1) + 1;
    float d = a2 / (PI * k * k);
    float vis = 0.5 / (ndl * sqrt(ndv * ndv * (1 - a2) + a2) + ndv * sqrt(ndl * ndl * (1 - a2) + a2));
    return d * vis * (f0 + (1 - f0) * pow(1 - vdh, 5));
}

bool lightVisible(float3 p, float3 n, uint light)
{
    float3 d = lights[light].pos - p - n * 0.03;
    float len = length(d);
    return visible(p + n * 0.03, d / len, len - 0.15);
}

// Irradiance from a light, without visibility.
float3 lightAt(uint i, float3 p, float3 n)
{
    Light l = lights[i];
    float3 d = l.pos - p;
    float d2 = max(dot(d, d), 0.25);
    float ndl = saturate(dot(n, d) / sqrt(d2));
    float x = d2 / (l.radius * l.radius);
    float window = saturate(1.0 - x * x);
    return l.color * (ndl * window * window / d2);
}
uint2 cellAt(float3 p)
{
    int2 c = clamp(int2((p.xz - f.gridMin) / f.gridCell), 0, int(f.gridDim) - 1);
    return cells[c.y * f.gridDim + c.x];
}

// ---- Raster: who is visible ----

struct Payload { uint item[32]; };
groupshared Payload payload;
groupshared uint visibleCount;

float4 project(float3 world)
{
    float3 d = world - f.eye.xyz;
    float w = dot(d, f.forward.xyz);
    return float4(dot(d, f.right.xyz) / dot(f.right.xyz, f.right.xyz) + f.jitter.x * 2.0 / f.width * w,
                  dot(d, f.up.xyz) / dot(f.up.xyz, f.up.xyz) - f.jitter.y * 2.0 / f.height * w, f.nearPlane, w);
}

bool occluded(float3 centre, float radius)
{
    float4 c = project(centre);
    float closest = c.w - radius;
    if (closest <= f.nearPlane || f.hizLevels == 0 || (f.flags & 2) == 0) return false;
    float2 ndc = c.xy / c.w;
    float2 extent = 1.5 * radius / (closest * float2(length(f.right.xyz), length(f.up.xyz)));
    float2 lo = saturate(float2(ndc.x - extent.x, -ndc.y - extent.y) * 0.5 + 0.5);
    float2 hi = saturate(float2(ndc.x + extent.x, -ndc.y + extent.y) * 0.5 + 0.5);
    float2 size = (hi - lo) * float2(f.hiz[0].y, f.hiz[0].z);
    uint level = uint(clamp(ceil(log2(max(max(size.x, size.y), 1.0))), 0.0, float(f.hizLevels - 1)));
    uint4 l = f.hiz[level];
    uint2 a = min(uint2(lo * float2(l.y, l.z)), uint2(l.y - 1, l.z - 1));
    uint2 b = min(uint2(hi * float2(l.y, l.z)), uint2(l.y - 1, l.z - 1));
    float farthest = 1;
    for (uint y = a.y; y <= b.y; y++)
        for (uint x = a.x; x <= b.x; x++)
            farthest = min(farthest, hiz[l.x + y * l.y + x]);
    return f.nearPlane / closest < farthest;
}

[numthreads(32, 1, 1)]
void amplify(uint3 group : SV_GroupID, uint3 lane : SV_GroupThreadID, uint index : SV_GroupIndex)
{
    if (index == 0) visibleCount = 0;
    GroupMemoryBarrierWithGroupSync();
    uint w = group.x * 32 + lane.x;
    if (w < pc.a)
    {
        uint2 item = work[w];
        Instance o = instances[item.x];
        ByteAddressBuffer data = ResourceDescriptorHeap[NonUniformResourceIndex(o.buffer)];
        uint at = o.meshletAt + item.y * 32;
        float3 centre = mul(o.world, float4(asfloat(data.Load3(at)), 1));
        float radius = asfloat(data.Load(at + 12)) * length(mul((float3x3)o.world, float3(1, 0, 0))) + asfloat(o.pad0);
        bool seen = true;
        for (uint p = 0; p < 5; p++)
            if (dot(f.planes[p].xyz, centre) + f.planes[p].w < -radius) seen = false;
        if (seen && occluded(centre, radius)) seen = false;
        if (seen)
        {
            uint slot;
            InterlockedAdd(visibleCount, 1, slot);
            payload.item[slot] = w;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    DispatchMesh(visibleCount, 1, 1, payload);
}

struct Vertex { float4 position : SV_Position; };
struct Primitive { uint id : SV_PrimitiveID; nointerpolation uint instance : INSTANCE; };

[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void mesh(uint3 group : SV_GroupID, uint index : SV_GroupIndex, in payload Payload p,
          out vertices Vertex v[64], out indices uint3 tris[124], out primitives Primitive prims[124])
{
    uint2 item = work[p.item[group.x]];
    Instance o = instances[item.x];
    ByteAddressBuffer data = ResourceDescriptorHeap[NonUniformResourceIndex(o.buffer)];
    uint at = o.meshletAt + item.y * 32;
    uint4 m = data.Load4(at + 16); // vertex first, triangle first, vertex count, triangle count
    SetMeshOutputCounts(m.z, m.w);
    for (uint i = index; i < m.z; i += 32)
    {
        uint vertex = data.Load(o.meshletVertexAt + (m.x + i) * 4);
        v[i].position = project(mul(o.world, float4(asfloat(data.Load3(o.vertexAt + vertex * 20)), 1)));
    }
    for (uint i = index; i < m.w; i += 32)
    {
        uint t = data.Load(o.meshletTriangleAt + (m.y + i) * 4);
        tris[i] = uint3(t & 255, (t >> 8) & 255, (t >> 16) & 255);
        prims[i].id = m.y + i;
        prims[i].instance = item.x;
    }
}

uint2 pixel(Vertex v, Primitive p) : SV_Target { return uint2(p.instance + 1, p.id); }

// ---- Depth pyramid for occlusion culling next frame ----

[numthreads(8, 8, 1)]
void reduce(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float> depth = ResourceDescriptorHeap[DEPTH_SRV];
    uint4 to = f.hiz[pc.a];
    if (id.x >= to.y || id.y >= to.z) return;
    float farthest = 1;
    for (uint y = 0; y < 2; y++)
        for (uint x = 0; x < 2; x++)
        {
            uint2 p = id.xy * 2 + uint2(x, y);
            if (pc.a == 0)
                farthest = min(farthest, depth[min(p, uint2(f.width - 1, f.height - 1))]);
            else
            {
                uint4 from = f.hiz[pc.a - 1];
                p = min(p, uint2(from.y - 1, from.z - 1));
                farthest = min(farthest, hiz[from.x + p.y * from.y + p.x]);
            }
        }
    hiz[to.x + id.y * to.y + id.x] = farthest;
}

// ---- Skinning: pose a character's vertices from the rest mesh ----
// pc: rest mesh (heap), posed mesh (heap), vertex count, first bone

[numthreads(64, 1, 1)]
void skin(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= pc.c) return;
    ByteAddressBuffer rest = ResourceDescriptorHeap[pc.a];
    RWByteAddressBuffer posed = ResourceDescriptorHeap[pc.b];
    float3 p = asfloat(rest.Load3(id.x * 20));
    uint bone = uint(asfloat(rest.Load(id.x * 20 + 16)) + 0.5); // second texture coordinate carries the bone
    posed.Store3(id.x * 20, asuint(mul(bones[pc.d + bone].m, float4(p, 1))));
}

// ---- Surfaces from the visibility buffer ----

float3 rayThrough(float2 pixelCentre)
{
    float2 uv = (pixelCentre - f.jitter.xy) / float2(f.width, f.height) * 2.0 - 1.0;
    return normalize(f.forward.xyz + uv.x * f.right.xyz - uv.y * f.up.xyz);
}

[numthreads(8, 8, 1)]
void resolve(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    Texture2D<uint2> visibility = ResourceDescriptorHeap[VISIBILITY_SRV];
    uint2 seen = visibility[id.xy];
    Packed s = (Packed)0;
    uint flatGuide = 0;
    if (seen.x != 0)
    {
        Instance o = instances[seen.x - 1];
        Triangle t = fetch(o, seen.y);
        float3 dir = rayThrough(float2(id.xy) + 0.5);
        float distance;
        float3 b = barycentrics(t, f.eye.xyz, dir, distance);
        b = saturate(b); b /= b.x + b.y + b.z;
        float3 pos = t.a * b.x + t.b * b.y + t.c * b.z;
        float2 uv = t.ta * b.x + t.tb * b.y + t.tc * b.z;
        float3 n = normalize(cross(t.b - t.a, t.c - t.a));
        if (dot(n, dir) > 0) n = -n;
        float footprint = distance * length(f.right.xyz) * 2.0 / f.outSize.x / max(dot(-dir, n), 0.25);
        // Where the rays of the next pixel across and down meet this triangle's plane.
        float texels = float(f.width) / f.outSize.x;
        for (uint axis = 0; axis < 2; axis++)
        {
            float3 next = rayThrough(float2(id.xy) + 0.5 + (axis == 0 ? float2(1, 0) : float2(0, 1)));
            float far_;
            float3 c = barycentrics(t, f.eye.xyz, next, far_);
            float3 moved = (t.a * c.x + t.b * c.y + t.c * c.z - pos) * texels;
            float2 uvMoved = (t.ta * c.x + t.tb * c.y + t.tc * c.z - uv) * texels;
            if (axis == 0) { stepX = moved; uvStepX = uvMoved; } else { stepY = moved; uvStepY = uvMoved; }
        }
        wantFeedback = true;
        Look look = material(t, t.material, o.tint, uv, pos, footprint, n);
        wantFeedback = false;
        float3 flatNormal = n;
        if (dot(look.normal, dir) < 0) n = look.normal;
        bool water = (t.material & 255) == 18 || ((t.material & 255) == 25 && uv.x > 0) || ((t.material & 255) == 28 && look.albedo.x < 0.3);
        if (water) n = flatNormal = waterNormal(pos.xz, distance);
        s.valid = 1; s.pos = pos; s.depth = distance; s.normal = packNormal(n);
        s.albedo = packColor(look.albedo); s.emissive = packColor(look.emissive * 0.25);
        s.material = uint(look.reflectivity * 255) | (water ? 256u : 0u);
        s.pad = uint(saturate(look.roughness) * 255) | (uint(saturate(look.metal) * 255) << 8) | (uint(saturate(look.ao) * 255) << 16);
        flatGuide = packNormal(flatNormal);
        // Where this point was on screen last frame, following the object's own motion.
        float3x3 r = (float3x3)o.world;
        float3 offset = pos - float3(o.world[0][3], o.world[1][3], o.world[2][3]);
        float3 local = mul(transpose(r), offset) / max(dot(r[0], r[0]), 1e-6);
        float3 was = mul(o.prevWorld, float4(local, 1));
        float3 d = was - f.prevEye.xyz;
        float z = dot(d, f.prevForward.xyz);
        float2 puv = float2(dot(d, f.prevRight.xyz) / dot(f.prevRight.xyz, f.prevRight.xyz),
                            -dot(d, f.prevUp.xyz) / dot(f.prevUp.xyz, f.prevUp.xyz)) / max(z, 0.001);
        s.prevPix = z > 0 ? (puv * 0.5 + 0.5) * float2(f.width, f.height) : float2(-1, -1);
    }
    gCur[pixelIndex(id.xy)] = s;
    guide[pixelIndex(id.xy)] = float4(s.pos, asfloat(flatGuide));
}

// ---- Lighting ----

struct Top { uint light[4]; float score[4]; };
Top strongest(float3 p, float3 n, uint2 cell)
{
    Top t = (Top)0;
    for (uint k = 0; k < cell.y; k++)
    {
        uint light = cellLights[cell.x + k];
        float lum = luminance(lightAt(light, p, n));
        for (uint a = 0; a < 4; a++)
            if (lum > t.score[a])
            {
                for (uint b = 3; b > a; b--) { t.light[b] = t.light[b - 1]; t.score[b] = t.score[b - 1]; }
                t.light[a] = light; t.score[a] = lum;
                break;
            }
    }
    return t;
}
bool inTop(Top t, uint light)
{
    for (uint a = 0; a < 4; a++)
        if (t.score[a] > 0 && t.light[a] == light) return true;
    return false;
}

// An even spread of values that moves every frame, so averaging over time converges.
float2 spread(uint2 p, uint k)
{
    float2 at = float2(p) + k * 5.588238;
    float n = float(f.frameIndex % 64);
    return float2(frac(52.9829189 * frac(dot(at, float2(0.06711056, 0.00583715))) + n * 0.7548776662),
                  frac(52.9829189 * frac(dot(at.yx + 19.19, float2(0.06711056, 0.00583715))) + n * 0.5698402910));
}
float3 inCone(float3 axis, float angle, float2 xi)
{
    float3 t = normalize(cross(abs(axis.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), axis)), b = cross(axis, t);
    float r = sqrt(xi.x) * angle, a = xi.y * 2 * PI;
    return normalize(axis + t * (cos(a) * r) + b * (sin(a) * r));
}

static const float SUN_SOFTNESS = 0.028; // radians; wider than the real sun for softer edges
static const float LAMP_SIZE = 0.6;      // metres

// Full resolution: sun, the 4 strongest lamps and one mirror ray. The light as if nothing
// were in the way goes to one buffer and the share that gets through to another; only the
// share is noisy, so only it is filtered.
[numthreads(8, 8, 1)]
void direct(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Packed s = gCur[i];
    float3 open = 0, reached = 0;
    if (s.valid != 0)
    {
        float3 n = unpackNormal(s.normal);
        float3 flatN = unpackNormal(asuint(guide[i].w));
        float3 from = s.pos + flatN * 0.05;
        bool water = (s.material & 256) != 0;
        float rough = (s.pad & 255) / 255.0, metal = ((s.pad >> 8) & 255) / 255.0;
        float3 albedo = unpackColor(s.albedo);
        float3 f0 = lerp(0.04, albedo, metal);
        float3 v = normalize(f.eye.xyz - s.pos);
        float3 shine = 0; // what comes off the surface, not tinted by its diffuse colour
        float facing = dot(n, f.sunDir.xyz);
        if (facing > 0 && dot(flatN, f.sunDir.xyz) > 0 && !water)
        {
            float3 light = f.sunColor.rgb * facing;
            open += light;
            if (visible(from, inCone(f.sunDir.xyz, SUN_SOFTNESS, spread(id.xy, 0)), 900))
            {
                reached += light;
                shine += min(glossy(n, v, f.sunDir.xyz, rough, f0) * light * PI, 4.0);
            }
        }
        Top t = strongest(s.pos, n, cellAt(s.pos));
        for (uint a = 0; a < 4; a++)
        {
            if (t.score[a] <= 0) continue;
            float3 irradiance = lightAt(t.light[a], s.pos, n);
            float3 light = irradiance / PI;
            open += light;
            float3 toLamp = normalize(lights[t.light[a]].pos - s.pos);
            float3 sheen = min(glossy(n, v, toLamp, rough, f0) * irradiance, 4.0);
            if (luminance(light) * f.exposure < 0.045) { reached += light; shine += sheen; continue; }
            float2 xi = spread(id.xy, a + 1);
            float z = xi.x * 2 - 1, r = sqrt(max(1 - z * z, 0.0)), angle = xi.y * 2 * PI;
            float3 to = lights[t.light[a]].pos + float3(cos(angle) * r, z, sin(angle) * r) * LAMP_SIZE - from;
            float distance = length(to);
            if (visible(from, to / distance, distance - 0.15)) { reached += light; shine += sheen; }
        }

        // One reflected ray for glass, water, metal and anything smooth enough to mirror.
        float reflectivity = (s.material & 255) / 255.0;
        float ndv = saturate(dot(n, v));
        float3 strength;
        if (water) strength = 0.02 + 0.98 * pow(1 - ndv, 5);
        else if (reflectivity > 0) strength = reflectivity * (0.25 + 0.75 * pow(1 - ndv, 3));
        else strength = (f0 + (max(1 - rough, f0) - f0) * pow(1 - ndv, 5)) * saturate(1 - rough * 1.8);
        if (max(strength.x, max(strength.y, strength.z)) > 0.02)
        {
            float3 half_ = n;
            if (rough > 0.06)
            {
                float2 xi = spread(id.xy, 7);
                float a2 = pow(rough, 4);
                float cosT = sqrt((1 - xi.y) / (1 + (a2 - 1) * xi.y)), sinT = sqrt(max(1 - cosT * cosT, 0.0));
                float3 side = normalize(cross(abs(n.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), n));
                half_ = normalize((side * cos(xi.x * 2 * PI) + cross(n, side) * sin(xi.x * 2 * PI)) * sinT + n * cosT);
            }
            float3 r = reflect(-v, half_);
            if (dot(r, flatN) < 0.02) r = reflect(-v, flatN);
            r.y = water ? max(r.y, 0.02) : r.y;
            Hit h = trace(from, r, 900, 0.002 + rough * 0.05);
            float3 seen;
            if (!h.valid) seen = sky(r, true);
            else if (!onScreen(h.pos, seen))
            {
                float lit = dot(h.normal, f.sunDir.xyz);
                float3 light = lit > 0 && visible(h.pos + h.normal * 0.05, f.sunDir.xyz, 900) ? f.sunColor.rgb * lit : 0;
                uint2 cell = cellAt(h.pos);
                for (uint k = 0; k < min(cell.y, 16); k++) light += lightAt(cellLights[cell.x + k], h.pos, h.normal) / PI * 0.5;
                light += sky(h.normal, false) * 0.4;
                seen = h.look.albedo * light + h.look.emissive;
            }
            shine += seen * strength;
        }
        // Glints and reflections travel with the glow of lamps and windows.
        if (dot(shine, shine) > 0) gCur[i].emissive = packColor((unpackColor(s.emissive) * 4.0 + shine) * 0.25);
    }
    sharp[i] = float4(open, 1);
    shadowRaw[i] = float4(open.x > 0 ? reached.x / max(open.x, 1e-5) : 1, open.y > 0 ? reached.y / max(open.y, 1e-5) : 1,
                          open.z > 0 ? reached.z / max(open.z, 1e-5) : 1, 1);
}

// Was this surface on screen last frame? Then where.
bool history(Packed s, out uint2 at)
{
    at = 0;
    if (s.valid == 0 || (f.flags & 2) == 0) return false;
    int2 q = int2(floor(s.prevPix + f.jitter.zw));
    if (any(q < 0) || q.x >= int(f.width) || q.y >= int(f.height)) return false;
    Packed old = gPrev[pixelIndex(q)];
    float3 n = unpackNormal(s.normal);
    at = uint2(q);
    return old.valid != 0 && dot(n, unpackNormal(old.normal)) > 0.6 && abs(dot(old.pos - s.pos, n)) < 0.02 * s.depth + 0.15;
}

[numthreads(8, 8, 1)]
void shadowTemporal(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    float3 c = shadowRaw[i].rgb;
    float n = 1;
    uint2 at;
    if (history(gCur[i], at))
    {
        float4 h = shadowPrev[pixelIndex(at)];
        n = min(h.a + 1, 20);
        c = lerp(h.rgb, c, 1.0 / n);
    }
    shadowCur[i] = float4(c, n);
}

[numthreads(8, 8, 1)]
void shadowFilter(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    float4 centre = shadowCur[i], mine = guide[i];
    float3 n = unpackNormal(asuint(mine.w)), sum = centre.rgb;
    float weight = 1;
    bool plain = true;
    for (int k = 0; k < 8 && plain; k++)
    {
        static const int2 ring[8] = { int2(-4, 0), int2(4, 0), int2(0, -4), int2(0, 4), int2(-2, -2), int2(2, -2), int2(-2, 2), int2(2, 2) };
        int2 q = clamp(int2(id.xy) + ring[k], int2(0, 0), int2(f.width, f.height) - 1);
        plain = all(abs(shadowCur[pixelIndex(q)].rgb - centre.rgb) < 0.02);
    }
    if (!plain && asuint(mine.w) != 0 && luminance(sharp[i].rgb) > 0)
    {
        float depth = length(mine.xyz - f.eye.xyz);
        int step = centre.a < 6 ? 4 : 2; // wider while there is little history
        for (int y = -1; y <= 1; y++)
            for (int x = -1; x <= 1; x++)
            {
                // Turned a little each frame, so the gaps between taps average out.
                int2 q = int2(id.xy) + int2(x, y) * step + int2(f.frameIndex & 1, (f.frameIndex >> 1) & 1) * int2(x != 0, y != 0);
                if ((x == 0 && y == 0) || any(q < 0) || q.x >= int(f.width) || q.y >= int(f.height)) continue;
                uint j = pixelIndex(q);
                float4 other = guide[j];
                if (asuint(other.w) == 0) continue;
                float w = exp(-(x * x + y * y) / 2.0) * pow(saturate(dot(n, unpackNormal(asuint(other.w)))), 32)
                        * exp(-abs(dot(other.xyz - mine.xyz, n)) / (0.004 * depth + 0.02));
                sum += shadowCur[j].rgb * w;
                weight += w;
            }
    }
    shadowOut[i] = float4(sum / weight, 1);
}

uint2 halfSize() { return uint2(f.width, f.height) / 2; }
uint halfIndex(uint2 p) { return ((p.y >> 3) * ((f.width / 2 + 7) >> 3) + (p.x >> 3)) * 64 + (p.y & 7) * 8 + (p.x & 7); }
uint2 fullPixel(uint2 p)
{
    static const uint2 offsets[4] = { uint2(0, 0), uint2(1, 1), uint2(1, 0), uint2(0, 1) };
    return min(p * 2 + offsets[f.frameIndex & 3], uint2(f.width, f.height) - 1);
}

float3 bounce(float3 p, float3 n, float2 xi, inout uint rng)
{
    float a = xi.x * 2 * PI, u = xi.y;
    float3 t = normalize(cross(abs(n.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), n));
    float3 b = cross(n, t);
    float3 dir = t * (cos(a) * sqrt(u)) + b * (sin(a) * sqrt(u)) + n * sqrt(1 - u);
    Hit h = trace(p + n * 0.03, dir, 250, 0.02);
    if (!h.valid) return min(sky(dir, false), 8.0);
    // Several bounces for free where the hit was on screen: it already holds its own bounced light.
    float3 before;
    if (onScreen(h.pos, before)) return before;
    float3 gi = h.look.emissive + h.look.albedo * sky(float3(0, 1, 0), false) * 0.12; // stands in for further bounces
    float lit = dot(h.normal, f.sunDir.xyz);
    if (lit > 0 && visible(h.pos + h.normal * 0.05, f.sunDir.xyz, 900)) gi += h.look.albedo * f.sunColor.rgb * lit;
    uint2 cell = cellAt(h.pos);
    if (cell.y > 0)
    {
        // Pick one of 8 candidates by brightness, then test it.
        float total = 0; uint pick = 0; float picked = 0;
        for (uint k = 0; k < 8; k++)
        {
            uint light = cellLights[cell.x + min(uint(rnd(rng) * cell.y), cell.y - 1)];
            float w = luminance(lightAt(light, h.pos, h.normal));
            total += w;
            if (w > 0 && rnd(rng) * total < w) { pick = light; picked = w; }
        }
        if (total > 0 && lightVisible(h.pos, h.normal, pick))
            gi += h.look.albedo / PI * lightAt(pick, h.pos, h.normal) * (total / 8.0 * cell.y / picked);
    }
    return min(gi, 8.0);
}

[numthreads(8, 8, 1)]
void bounceHalf(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= halfSize())) return;
    uint hi = halfIndex(id.xy);
    uint2 pixelAt = fullPixel(id.xy);
    Packed s = gCur[pixelIndex(pixelAt)];
    guideHalf[hi] = guide[pixelIndex(pixelAt)];
    float3 radiance = 0;
    if (s.valid != 0)
    {
        float3 n = unpackNormal(s.normal);
        uint rng = seedFor(id.xy, 4);
        uint2 cell = cellAt(s.pos);
        Top t = strongest(s.pos, n, cell);
        float total = 0; uint pick = 0; float3 pickLight = 0;
        for (uint k = 0; k < cell.y; k++)
        {
            uint light = cellLights[cell.x + k];
            if (inTop(t, light)) continue;
            float3 e = lightAt(light, s.pos, n);
            float lum = luminance(e);
            total += lum;
            if (lum > 0 && rnd(rng) * total < lum) { pick = light; pickLight = e; }
        }
        if (total > 0 && lightVisible(s.pos, n, pick)) radiance = pickLight / luminance(pickLight) * total / PI;
        float3 gi = 0;
        for (uint k = 0; k < 2; k++)
        {
            float index = float(f.frameIndex * 2 + k);
            float2 at = float2(id.xy);
            float2 xi = float2(frac(52.9829189 * frac(dot(at, float2(0.06711056, 0.00583715))) + index * 0.7548776662),
                               frac(52.9829189 * frac(dot(at.yx + 17.0, float2(0.06711056, 0.00583715))) + index * 0.5698402910));
            gi += bounce(s.pos, n, xi, rng);
        }
        radiance += gi / 2;
    }
    noisy[hi] = float4(radiance, 0);
}

[numthreads(8, 8, 1)]
void temporalHalf(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= halfSize())) return;
    uint hi = halfIndex(id.xy);
    Packed s = gCur[pixelIndex(fullPixel(id.xy))];
    float3 c = noisy[hi].rgb;
    float n = 1;
    if (s.valid != 0 && (f.flags & 2) != 0)
    {
        int2 q = int2(floor(s.prevPix));
        if (all(q >= 0) && q.x < int(f.width) && q.y < int(f.height))
        {
            Packed old = gPrev[pixelIndex(q)];
            float3 normal = unpackNormal(s.normal);
            if (old.valid != 0 && dot(normal, unpackNormal(old.normal)) > 0.6 && abs(dot(old.pos - s.pos, normal)) < 0.02 * s.depth + 0.15)
            {
                float4 h = histPrev[halfIndex(min(uint2(q) / 2, halfSize() - 1))];
                if (h.a > 0)
                {
                    n = min(h.a + 1, 32);
                    c = lerp(h.rgb, c, 1.0 / n);
                }
            }
        }
    }
    histCur[hi] = float4(c, n);
    filterA[hi] = float4(c, n);
}

[numthreads(8, 8, 1)]
void atrousHalf(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= halfSize())) return;
    uint i = halfIndex(id.xy);
    int step = int(pc.a & 0xff);
    bool fromA = (pc.a & 0x100) == 0;
    float4 centre = fromA ? filterA[i] : filterB[i];
    float4 centreGuide = guideHalf[i];
    float3 normal = unpackNormal(asuint(centreGuide.w));
    float depth = length(centreGuide.xyz - f.eye.xyz);
    float3 sum = 0;
    float weight = 0;
    static const float kernel[2] = { 0.5, 0.25 };
    // Judge neighbours against the local average, not against one noisy pixel.
    float middle = luminance(centre.rgb), count = 1;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 q = int2(id.xy) + int2(x, y);
            if ((x == 0 && y == 0) || any(q < 0) || any(q >= int2(halfSize()))) continue;
            uint j = halfIndex(q);
            float4 o = guideHalf[j];
            if (asuint(o.w) == 0 || dot(normal, unpackNormal(asuint(o.w))) < 0.9) continue;
            middle += luminance(fromA ? filterA[j].rgb : filterB[j].rgb);
            count += 1;
        }
    middle /= count;
    float tolerance = 4.0 / sqrt(max(centre.a, 1)) * (middle + 0.02);
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 q = int2(id.xy) + int2(x, y) * step;
            if (any(q < 0) || any(q >= int2(halfSize()))) continue;
            uint j = halfIndex(q);
            float4 o = guideHalf[j];
            if (asuint(o.w) == 0) continue;
            float3 c = fromA ? filterA[j].rgb : filterB[j].rgb;
            float w = kernel[abs(x)] * kernel[abs(y)]
                    * pow(saturate(dot(normal, unpackNormal(asuint(o.w)))), 64)
                    * exp(-abs(dot(o.xyz - centreGuide.xyz, normal)) / (0.02 * depth + 0.02))
                    * exp(-abs(luminance(c) - middle) / tolerance);
            sum += c * w;
            weight += w;
        }
    float4 result = float4(weight > 0 ? sum / weight : centre.rgb, centre.a);
    if (fromA) filterB[i] = result; else filterA[i] = result;
}

[numthreads(8, 8, 1)]
void composite(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Packed s = gCur[i];
    float3 dir = rayThrough(float2(id.xy) + 0.5);
    float3 c;
    if (s.valid == 0)
    {
        c = sky(dir, true);
        if (dir.y < 0.035) c = lerp(horizonHaze(dir), c, smoothstep(0.0, 0.035, dir.y));
    }
    else
    {
        float3 n = unpackNormal(asuint(guide[i].w));
        float2 pos = (float2(id.xy) + 0.5) * 0.5 - 0.5;
        int2 base = int2(floor(pos));
        float2 t = pos - base;
        float3 sum = 0;
        float weight = 0;
        for (int y = 0; y <= 1; y++)
            for (int x = 0; x <= 1; x++)
            {
                uint j = halfIndex(clamp(base + int2(x, y), int2(0, 0), int2(halfSize()) - 1));
                float4 o = guideHalf[j];
                if (asuint(o.w) == 0) continue;
                float w = (x ? t.x : 1 - t.x) * (y ? t.y : 1 - t.y) + 1e-3;
                w *= pow(saturate(dot(n, unpackNormal(asuint(o.w)))), 32) * exp(-abs(dot(o.xyz - s.pos, n)) / (0.02 * s.depth + 0.02));
                sum += filterB[j].rgb * w;
                weight += w;
            }
        float3 soft = weight > 1e-5 ? sum / weight : filterB[halfIndex(min(id.xy / 2, halfSize() - 1))].rgb;
        float metal = ((s.pad >> 8) & 255) / 255.0, ao = ((s.pad >> 16) & 255) / 255.0;
        float3 albedo = unpackColor(s.albedo);
        // Metals have no diffuse colour; their soft surroundings are tinted by it instead.
        c = unpackColor(s.emissive) * 4.0 + albedo * ((1 - metal) * (sharp[i].rgb * shadowOut[i].rgb + soft * ao) + metal * soft * 0.5);
        // Haze with distance, complete before the sea and land end at 12 km. The sky fades into
        // the same colour at its foot, so there is no line where they meet.
        float3 haze = horizonHaze(dir);
        float clear = exp(-s.depth * (f.sunDir.w < 0.5 ? 0.00035 : 0.00025)) * (1 - smoothstep(4000.0, 11000.0, s.depth));
        c = lerp(haze, c, clear);
    }
    hdr[i] = float4(c, 1);
}

// Clears the counters: brightness sum and count, then one "sharpest mip wanted" per material.
[numthreads(64, 1, 1)]
void frameStart(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= pc.a) return;
    RWByteAddressBuffer stats = ResourceDescriptorHeap[STATS_UAV];
    stats.Store(id.x * 4, id.x < 4 ? 0u : 0xffffffffu);
}

// Average brightness from a grid of pixels, for automatic exposure.
[numthreads(8, 8, 1)]
void meter(uint3 id : SV_DispatchThreadID)
{
    uint2 p = id.xy * 16 + 8;
    if (p.x >= f.width || p.y >= f.height) return;
    RWByteAddressBuffer stats = ResourceDescriptorHeap[STATS_UAV];
    float l = log2(luminance(hdr[pixelIndex(p)].rgb) + 1e-4);
    stats.InterlockedAdd(0, uint((clamp(l, -12.0, 8.0) + 12.0) * 256.0));
    stats.InterlockedAdd(4, 1);
}

// Bloom: a chain of five ever smaller copies of the bright parts, added back together.
#define BLOOM_LEVELS 5
uint2 bloomSize(uint level) { return max(uint2(f.width, f.height) >> level, 1); }
uint bloomAt(uint level, uint2 p)
{
    uint offset = 0;
    for (uint l = 1; l < level; l++) offset += bloomSize(l).x * bloomSize(l).y;
    return offset + p.y * bloomSize(level).x + p.x;
}
float3 bloomRead(uint level, float2 uv)
{
    RWStructuredBuffer<float4> bloom = ResourceDescriptorHeap[BLOOM_UAV];
    int2 last = int2(bloomSize(level)) - 1;
    float2 at = uv * bloomSize(level) - 0.5, k = frac(at);
    int2 base = int2(floor(at));
    float3 a = bloom[bloomAt(level, clamp(base, 0, last))].rgb, b = bloom[bloomAt(level, clamp(base + int2(1, 0), 0, last))].rgb;
    float3 c = bloom[bloomAt(level, clamp(base + int2(0, 1), 0, last))].rgb, d = bloom[bloomAt(level, clamp(base + int2(1, 1), 0, last))].rgb;
    return lerp(lerp(a, b, k.x), lerp(c, d, k.x), k.y);
}
[numthreads(8, 8, 1)]
void bloomDown(uint3 id : SV_DispatchThreadID)
{
    uint level = pc.a;
    if (any(id.xy >= bloomSize(level))) return;
    RWStructuredBuffer<float4> bloom = ResourceDescriptorHeap[BLOOM_UAV];
    float3 sum = 0;
    for (uint k = 0; k < 4; k++)
    {
        uint2 offset = uint2(k & 1, k >> 1);
        if (level == 1)
        {
            uint2 p = min(id.xy * 2 + offset, uint2(f.width, f.height) - 1);
            float3 c = hdr[pixelIndex(p)].rgb * f.exposure;
            float bright = luminance(c);
            sum += min(c * (max(bright - 1.0, 0.0) / max(bright, 1e-4)), 20.0);
        }
        else sum += bloom[bloomAt(level - 1, min(id.xy * 2 + offset, bloomSize(level - 1) - 1))].rgb;
    }
    bloom[bloomAt(level, id.xy)] = float4(sum / 4, 1);
}
[numthreads(8, 8, 1)]
void bloomUp(uint3 id : SV_DispatchThreadID)
{
    uint level = pc.a;
    if (any(id.xy >= bloomSize(level))) return;
    RWStructuredBuffer<float4> bloom = ResourceDescriptorHeap[BLOOM_UAV];
    bloom[bloomAt(level, id.xy)].rgb += bloomRead(level + 1, (float2(id.xy) + 0.5) / bloomSize(level));
}

// Temporal anti-aliasing: each frame samples a slightly different point in the pixel.
float3 squash(float3 c) { return c / (1 + luminance(c)); }
float3 unsquash(float3 c) { return c / max(1 - luminance(c), 1e-3); }

uint outIndex(uint2 p) { return ((p.y >> 3) * (f.outSize.x >> 3) + (p.x >> 3)) * 64 + (p.y & 7) * 8 + (p.x & 7); }

float3 pastAt(float2 pixel)
{
    // Catmull-Rom, which keeps the history sharp.
    float2 at = pixel - 0.5, t = frac(at);
    if (all(abs(t - round(t)) < 0.02)) return taaPrev[outIndex(clamp(int2(round(at)), int2(0, 0), int2(f.outSize.xy) - 1))].rgb;
    int2 base = int2(floor(at));
    float2 w[4] = { t * (-0.5 + t * (1 - 0.5 * t)), 1 + t * t * (-2.5 + 1.5 * t), t * (0.5 + t * (2 - 1.5 * t)), t * t * (-0.5 + 0.5 * t) };
    float3 sum = 0;
    float total = 0;
    for (int y = 0; y < 4; y++)
        for (int x = 0; x < 4; x++)
        {
            if ((x == 0 || x == 3) && (y == 0 || y == 3)) continue;
            int2 q = clamp(base + int2(x - 1, y - 1), int2(0, 0), int2(f.outSize.xy) - 1);
            sum += taaPrev[outIndex(q)].rgb * w[x].x * w[y].y;
            total += w[x].x * w[y].y;
        }
    return max(sum / total, 0);
}

[numthreads(8, 8, 1)]
void taa(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.outSize.x || id.y >= f.outSize.y) return;
    // This output pixel, in render pixels, and the sample that landed nearest to it this frame.
    float scale = float(f.outSize.x) / f.width;
    float2 pos = (float2(id.xy) + 0.5) / scale;
    int2 last = int2(f.width, f.height) - 1;
    int2 k = clamp(int2(floor(pos + f.jitter.xy)), int2(0, 0), last);
    uint i = pixelIndex(k);
    float3 now = squash(hdr[i].rgb * f.exposure), mean = 0, square = 0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 q = clamp(k + int2(x, y), int2(0, 0), last);
            float3 v = squash(hdr[pixelIndex(q)].rgb * f.exposure);
            mean += v;
            square += v * v;
        }
    mean /= 9;
    float3 deviation = sqrt(max(square / 9 - mean * mean, 0));

    Packed s = gCur[i];
    float2 sampled = float2(k) + 0.5 - f.jitter.xy;  // where on screen this sample was taken
    float2 was = pos + s.prevPix - sampled;          // the surface's motion, applied to this pixel
    if (s.valid == 0)
    {
        float3 dir = rayThrough(pos + f.jitter.xy);
        float z = dot(dir, f.prevForward.xyz);
        float2 uv = float2(dot(dir, f.prevRight.xyz) / dot(f.prevRight.xyz, f.prevRight.xyz),
                           -dot(dir, f.prevUp.xyz) / dot(f.prevUp.xyz, f.prevUp.xyz)) / max(z, 0.001);
        was = (uv * 0.5 + 0.5) * float2(f.width, f.height);
    }
    // When upscaling, a sample counts for more the closer it landed to the output pixel.
    float2 off = (sampled - pos) * scale;
    float near_ = scale > 1.001 ? exp(-2.5 * dot(off, off)) : 1.0;
    float blend = scale > 1.001 ? lerp(0.015, 0.2, near_) : 0.1;
    bool usable = (f.flags & 2) != 0 && all(was >= 0) && was.x < f.width && was.y < f.height;
    float3 result = now;
    if (usable)
    {
        float wide = scale > 1.001 ? 1.5 : 1.25;
        float3 past = clamp(pastAt(was * scale), mean - deviation * wide, mean + deviation * wide);
        result = lerp(past, now, blend);
    }
    else if (scale > 1.001)
    {
        // No history here yet: stretch this frame smoothly instead of showing blocks.
        float2 at = pos + f.jitter.xy - 0.5, t = frac(at);
        int2 base = int2(floor(at));
        float3 a = hdr[pixelIndex(clamp(base, int2(0, 0), last))].rgb, b = hdr[pixelIndex(clamp(base + int2(1, 0), int2(0, 0), last))].rgb;
        float3 c = hdr[pixelIndex(clamp(base + int2(0, 1), int2(0, 0), last))].rgb, d = hdr[pixelIndex(clamp(base + int2(1, 1), int2(0, 0), last))].rgb;
        result = squash(lerp(lerp(a, b, t.x), lerp(c, d, t.x), t.y) * f.exposure);
    }
    taaCur[outIndex(id.xy)] = float4(result, 1);
    float3 c = unsquash(result) + bloomRead(1, pos / float2(f.width, f.height)) * 0.06;
    c = c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14);
    float3 out8 = pow(saturate(c), 1.0 / 2.2) * 255.0 + hash21(float2(id.xy) + frac(f.time)); // dither away banding
    uint3 b = uint3(min(out8, 255.0));
    output[id.y * f.outSize.x + id.x] = b.r | (b.g << 8) | (b.b << 16) | 0xff000000;
}
