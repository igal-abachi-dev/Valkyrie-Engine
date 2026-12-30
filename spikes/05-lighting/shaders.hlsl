// Spike 5: night city, 1,000 lights, moving cars. One root signature, every
// screen-sized resource is a structured buffer.
// Modes: ReSTIR DI + one-bounce GI + denoiser, a hybrid fallback, and an exact
// direct-light reference.

struct Frame
{
    float4 eye, right, up, forward;          // right/up are scaled by the field of view
    float4 prevEye, prevRight, prevUp, prevForward;
    uint width, height, frameIndex, lightCount;
    float gridMin; float gridCell; uint gridDim; uint flags; // 1 = GI, 2 = keep history
};
struct Constants { uint stage; };

struct Light { float3 pos; float radius; float3 color; float pad; };
struct Car { float4 cur; float4 prev; };     // x, z, cos, sin
struct Surface { float3 pos; float depth; float3 normal; uint instance; float3 albedo; uint valid; float3 emissive; float pad; float2 prevPix; float2 pad2; };
struct Reservoir { uint light; float W; float M; float pHat; };

ConstantBuffer<Frame> f : register(b0);
ConstantBuffer<Constants> pc : register(b1);

RaytracingAccelerationStructure scene : register(t0);
StructuredBuffer<float3> vertices : register(t1);
StructuredBuffer<uint> indices : register(t2);
StructuredBuffer<uint> triMaterial : register(t3);
StructuredBuffer<Light> lights : register(t4);
StructuredBuffer<uint2> cells : register(t5);        // offset, count
StructuredBuffer<uint> cellLights : register(t6);
StructuredBuffer<Car> cars : register(t7);

// Stored form of a surface: 48 bytes instead of 80.
struct Packed { float3 pos; float depth; float2 prevPix; uint normal; uint instance; uint albedo; uint emissive; uint valid; uint pad; };
RWStructuredBuffer<Packed> gCur : register(u0);
RWStructuredBuffer<Packed> gPrev : register(u1);
RWStructuredBuffer<Reservoir> resTemporal : register(u2);
RWStructuredBuffer<Reservoir> resHistory : register(u3);
RWStructuredBuffer<float4> noisy : register(u4);     // demodulated irradiance
RWStructuredBuffer<float4> histCur : register(u5);   // rgb, sample count
RWStructuredBuffer<float4> histPrev : register(u6);
RWStructuredBuffer<float4> filterA : register(u7);
RWStructuredBuffer<float4> filterB : register(u8);
RWStructuredBuffer<uint> output : register(u9);
// What the filters need of a surface, in 16 bytes: position and packed normal.
RWStructuredBuffer<float4> guide : register(u10);
RWStructuredBuffer<float4> sharp : register(u11);     // hybrid: direct light with hard shadows
RWStructuredBuffer<float4> guideHalf : register(u12); // hybrid: guide of the half-resolution pixels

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
// Screen buffers are stored in 8x8 tiles so that vertical neighbours are close
// in memory. Widths and heights used here are multiples of 8.
uint pixelIndex(uint2 p) { return ((p.y >> 3) * (f.width >> 3) + (p.x >> 3)) * 64 + (p.y & 7) * 8 + (p.x & 7); }
uint packNormal(float3 n) { uint3 q = uint3(saturate(n * 0.5 + 0.5) * 1023.0 + 0.5); return q.x | (q.y << 10) | (q.z << 20) | 0x40000000u; }
float3 unpackNormal(uint v) { return float3(v & 1023, (v >> 10) & 1023, (v >> 20) & 1023) / 1023.0 * 2.0 - 1.0; }

uint packColor(float3 c) { uint3 q = uint3(saturate(c) * 1023.0 + 0.5); return q.x | (q.y << 10) | (q.z << 20); }
float3 unpackColor(uint v) { return float3(v & 1023, (v >> 10) & 1023, (v >> 20) & 1023) / 1023.0; }
Surface unpackSurface(Packed p)
{
    Surface s = (Surface)0;
    s.pos = p.pos; s.depth = p.depth; s.prevPix = p.prevPix; s.instance = p.instance; s.valid = p.valid;
    s.normal = unpackNormal(p.normal); s.albedo = unpackColor(p.albedo); s.emissive = unpackColor(p.emissive);
    return s;
}
Packed packSurface(Surface s)
{
    Packed p = { s.pos, s.depth, s.prevPix, packNormal(s.normal), s.instance, packColor(s.albedo), packColor(s.emissive), s.valid, 0 };
    return p;
}

// ---- Scene lookups ----

struct Hit { bool valid; float t; float3 pos; float3 normal; uint instance; float3 albedo; float3 emissive; };

float3 carToWorld(float3 v, float4 c) { return float3(c.x + v.x * c.z - v.z * c.w, v.y, c.y + v.x * c.w + v.z * c.z); }
float3 worldToCar(float3 p, float4 c) { float2 d = p.xz - c.xy; return float3(d.x * c.z + d.y * c.w, p.y, -d.x * c.w + d.y * c.z); }

float hash21(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }

Hit trace(float3 origin, float3 dir, float tmax)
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
    h.instance = q.CommittedInstanceIndex();
    uint tri = q.CommittedInstanceID() + q.CommittedPrimitiveIndex();
    float3 a = vertices[indices[tri * 3]], b = vertices[indices[tri * 3 + 1]], c = vertices[indices[tri * 3 + 2]];
    if (h.instance > 0)
    {
        float4 car = cars[h.instance - 1].cur;
        a = carToWorld(a, car); b = carToWorld(b, car); c = carToWorld(c, car);
    }
    h.normal = normalize(cross(b - a, c - a));
    if (dot(h.normal, dir) > 0) h.normal = -h.normal;
    uint material = triMaterial[tri];
    h.albedo = material == 0 ? 0.12 : material == 1 ? 0.06 : material == 3 ? 0.2 : float3(0.45, 0.4, 0.34);
    if (material == 4)
        h.albedo = 0.15 + 0.6 * float3(hash21(float2(h.instance, 1)), hash21(float2(h.instance, 2)), hash21(float2(h.instance, 3)));
    if (material == 2)
    {
        // Windows: a grid along the wall, a third of them lit.
        float2 tangent = normalize(float2(-h.normal.z, h.normal.x));
        float2 cell = float2(dot(h.pos.xz, tangent) / 2.4, h.pos.y / 3.2);
        float2 local = frac(cell);
        if (local.x > 0.25 && local.x < 0.75 && local.y > 0.35 && local.y < 0.8 && h.pos.y > 3.0)
        {
            float r = hash21(floor(cell) + floor(float2(dot(a.xz, 1.0), dot(a.xz, float2(1.0, -1.0)))));
            h.albedo = 0.04;
            if (r < 0.33) h.emissive = lerp(float3(1.0, 0.7, 0.35), float3(0.55, 0.7, 1.0), step(0.24, r)) * 0.9;
        }
    }
    return h;
}

bool visible(float3 p, float3 n, float3 target)
{
    float3 origin = p + n * 0.03;
    float3 d = target - origin;
    float len = length(d);
    RayDesc ray; ray.Origin = origin; ray.Direction = d / len; ray.TMin = 0.02; ray.TMax = len - 0.1;
    RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0xff, ray);
    while (q.Proceed()) {}
    return q.CommittedStatus() == COMMITTED_NOTHING;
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

// ---- Reservoirs ----

struct Stream { uint light; float pHat; float wSum; float M; };

void streamAdd(inout Stream s, uint light, float pHat, float w, float M, inout uint rng)
{
    s.wSum += w;
    s.M += M;
    if (w > 0 && rnd(rng) * s.wSum < w) { s.light = light; s.pHat = pHat; }
}

Reservoir finish(Stream s)
{
    Reservoir r;
    r.light = s.light; r.M = s.M; r.pHat = s.pHat;
    r.W = s.pHat > 0 ? s.wSum / (s.M * s.pHat) : 0;
    return r;
}

// Resampled importance sampling from the light list of the surface's cell.
Reservoir sampleCell(float3 p, float3 n, uint candidates, inout uint rng)
{
    Stream s = { 0, 0, 0, 0 };
    uint2 cell = cellAt(p);
    if (cell.y == 0) return finish(s);
    for (uint k = 0; k < candidates; k++)
    {
        uint light = cellLights[cell.x + min(uint(rnd(rng) * cell.y), cell.y - 1)];
        float pHat = luminance(lightAt(light, p, n));
        streamAdd(s, light, pHat, pHat * cell.y, 1, rng);
    }
    return finish(s);
}

bool similar(Surface a, Surface b)
{
    return b.valid != 0 && dot(a.normal, b.normal) > 0.9 && abs(dot(b.pos - a.pos, a.normal)) < 0.02 * a.depth + 0.1;
}

bool history(Surface s, out uint index)
{
    index = 0;
    if ((f.flags & 2) == 0) return false;
    int2 q = int2(floor(s.prevPix));
    if (any(q < 0) || q.x >= int(f.width) || q.y >= int(f.height)) return false;
    index = pixelIndex(q);
    return similar(s, unpackSurface(gPrev[index]));
}

// ---- Passes ----

[numthreads(8, 8, 1)]
void primary(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    float2 uv = (float2(id.xy) + 0.5) / float2(f.width, f.height) * 2.0 - 1.0;
    float3 dir = normalize(f.forward.xyz + uv.x * f.right.xyz - uv.y * f.up.xyz);
    Hit h = trace(f.eye.xyz, dir, 3000);
    Surface s = (Surface)0;
    s.instance = h.instance;
    if (h.valid)
    {
        s.valid = 1; s.pos = h.pos; s.depth = h.t; s.normal = h.normal; s.albedo = h.albedo; s.emissive = h.emissive;
        float3 was = h.pos;
        if (h.instance > 0)
        {
            Car car = cars[h.instance - 1];
            was = carToWorld(worldToCar(h.pos, car.cur), car.prev);
        }
        float3 d = was - f.prevEye.xyz;
        float z = dot(d, f.prevForward.xyz);
        float2 puv = float2(dot(d, f.prevRight.xyz) / dot(f.prevRight.xyz, f.prevRight.xyz),
                            -dot(d, f.prevUp.xyz) / dot(f.prevUp.xyz, f.prevUp.xyz)) / max(z, 0.001);
        s.prevPix = z > 0 ? (puv * 0.5 + 0.5) * float2(f.width, f.height) : float2(-1, -1);
    }
    gCur[pixelIndex(id.xy)] = packSurface(s);
    guide[pixelIndex(id.xy)] = float4(s.pos, asfloat(s.valid != 0 ? packNormal(s.normal) : 0u));
}

// ReSTIR, first half: new candidates, a visibility test, then last frame.
[numthreads(8, 8, 1)]
void restirTemporal(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    Reservoir r = (Reservoir)0;
    if (s.valid != 0)
    {
        uint rng = seedFor(id.xy, 1);
        Reservoir fresh = sampleCell(s.pos, s.normal, 16, rng);
        if (fresh.W > 0 && !visible(s.pos, s.normal, lights[fresh.light].pos)) fresh.W = 0;
        Stream st = { 0, 0, 0, 0 };
        streamAdd(st, fresh.light, fresh.pHat, fresh.pHat * fresh.W * fresh.M, fresh.M, rng);
        uint h;
        if (history(s, h))
        {
            Reservoir old = resHistory[h];
            float M = min(old.M, 20.0 * 16.0);
            float pHat = luminance(lightAt(old.light, s.pos, s.normal));
            streamAdd(st, old.light, pHat, pHat * old.W * M, M, rng);
        }
        r = finish(st);
    }
    resTemporal[i] = r;
}

// ReSTIR, second half: borrow from neighbours, shade with one shadow ray.
[numthreads(8, 8, 1)]
void restirSpatial(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    float3 radiance = 0;
    Reservoir r = (Reservoir)0;
    if (s.valid != 0)
    {
        uint rng = seedFor(id.xy, 2);
        Stream st = { 0, 0, 0, 0 };
        Reservoir own = resTemporal[i];
        streamAdd(st, own.light, own.pHat, own.pHat * own.W * own.M, own.M, rng);
        for (uint k = 0; k < 4; k++)
        {
            float angle = rnd(rng) * 2 * PI, radius = sqrt(rnd(rng)) * 24.0;
            int2 q = int2(id.xy) + int2(cos(angle) * radius, sin(angle) * radius);
            if (any(q < 0) || q.x >= int(f.width) || q.y >= int(f.height)) continue;
            uint j = pixelIndex(q);
            float4 other = guide[j];
            if (asuint(other.w) == 0 || dot(s.normal, unpackNormal(asuint(other.w))) < 0.9
                || abs(dot(other.xyz - s.pos, s.normal)) > 0.02 * s.depth + 0.1) continue;
            Reservoir n = resTemporal[j];
            float pHat = luminance(lightAt(n.light, s.pos, s.normal));
            streamAdd(st, n.light, pHat, pHat * n.W * n.M, n.M, rng);
        }
        r = finish(st);
        if (r.W > 0)
        {
            if (visible(s.pos, s.normal, lights[r.light].pos)) radiance = lightAt(r.light, s.pos, s.normal) * r.W / PI;
            else r.W = 0;
        }
    }
    resHistory[i] = r;
    noisy[i] = float4(radiance, 0);
}

float3 bounce(Surface s, inout uint rng);
float3 bounceFrom(Surface s, float2 xi, inout uint rng);
// Quality switches for the half-resolution light (bits 8.. of the flags).
bool tune(uint bit) { return (f.flags & (256u << bit)) != 0; }

// One bounce: a cosine-weighted ray, direct light at the far end.
[numthreads(8, 8, 1)]
void indirect(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    if (s.valid == 0) return;
    uint rng = seedFor(id.xy, 3);
    noisy[i].rgb += bounce(s, rng);
}

// Light arriving after one bounce, from one random direction.
float3 bounce(Surface s, inout uint rng)
{
    float x = rnd(rng), y = rnd(rng);
    return bounceFrom(s, float2(x, y), rng);
}
// xi picks the direction.
float3 bounceFrom(Surface s, float2 xi, inout uint rng)
{
    float a = xi.x * 2 * PI, u = xi.y;
    float3 t = normalize(cross(abs(s.normal.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), s.normal));
    float3 b = cross(s.normal, t);
    float3 dir = t * (cos(a) * sqrt(u)) + b * (sin(a) * sqrt(u)) + s.normal * sqrt(1 - u);
    Hit h = trace(s.pos + s.normal * 0.03, dir, 200);
    float3 gi = 0;
    if (h.valid)
    {
        gi = h.emissive;
        Reservoir r = sampleCell(h.pos, h.normal, 8, rng);
        if (r.W > 0 && visible(h.pos, h.normal, lights[r.light].pos))
            gi += h.albedo / PI * lightAt(r.light, h.pos, h.normal) * r.W;
    }
    else gi = float3(0.004, 0.006, 0.012); // night sky
    return min(gi, 8.0);
}

[numthreads(8, 8, 1)]
void temporalFilter(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    float3 c = noisy[i].rgb;
    float n = 1;
    uint h;
    if (s.valid != 0 && history(s, h))
    {
        float4 old = histPrev[h];
        n = min(old.a + 1, 32);
        c = lerp(old.rgb, c, 1.0 / n);
    }
    histCur[i] = float4(c, n);
    filterA[i] = float4(c, n);
}

// Edge-aware a-trous wavelet step; stage holds the step size (1, 2, 4, 8).
[numthreads(8, 8, 1)]
void atrous(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    int step = int(pc.stage & 0xff);
    bool fromA = (pc.stage & 0x100) == 0;
    float4 centre = fromA ? filterA[i] : filterB[i];
    float4 centreGuide = guide[i];
    float3 normal = unpackNormal(asuint(centreGuide.w));
    float depth = length(centreGuide.xyz - f.eye.xyz);
    float3 sum = 0;
    float weight = 0;
    static const float kernel[2] = { 0.5, 0.25 };   // 3x3 taps
    float tolerance = 4.0 / sqrt(centre.a) * (luminance(centre.rgb) + 0.02);
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 q = int2(id.xy) + int2(x, y) * step;
            if (any(q < 0) || q.x >= int(f.width) || q.y >= int(f.height)) continue;
            uint j = pixelIndex(q);
            float4 o = guide[j];
            if (asuint(o.w) == 0) continue;
            float3 c = fromA ? filterA[j].rgb : filterB[j].rgb;
            float w = kernel[abs(x)] * kernel[abs(y)]
                    * pow(saturate(dot(normal, unpackNormal(asuint(o.w)))), 64)
                    * exp(-abs(dot(o.xyz - centreGuide.xyz, normal)) / (0.02 * depth + 0.02))
                    * exp(-abs(luminance(c) - luminance(centre.rgb)) / tolerance);
            sum += c * w;
            weight += w;
        }
    float4 result = float4(weight > 0 ? sum / weight : centre.rgb, centre.a);
    if (fromA) filterB[i] = result; else filterA[i] = result;
}

// Fallback: every light of the cell unshadowed, shadow rays for the 4 strongest.
[numthreads(8, 8, 1)]
void hybrid(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    float3 sum = 0;
    if (s.valid != 0)
    {
        uint best[4] = { 0, 0, 0, 0 };
        float score[4] = { 0, 0, 0, 0 };
        uint2 cell = cellAt(s.pos);
        for (uint k = 0; k < cell.y; k++)
        {
            uint light = cellLights[cell.x + k];
            float3 e = lightAt(light, s.pos, s.normal);
            float lum = luminance(e);
            sum += e;
            for (uint a = 0; a < 4; a++)
                if (lum > score[a])
                {
                    for (uint b = 3; b > a; b--) { best[b] = best[b - 1]; score[b] = score[b - 1]; }
                    best[a] = light; score[a] = lum;
                    break;
                }
        }
        for (uint a = 0; a < 4; a++)
            if (score[a] > 0 && !visible(s.pos, s.normal, lights[best[a]].pos)) sum -= lightAt(best[a], s.pos, s.normal);
        sum = max(sum, 0) / PI + 0.006; // flat ambient instead of bounce light
    }
    filterA[i] = float4(sum, 1);
}

// Exact direct light: every light of the cell, each with its own shadow ray.
[numthreads(8, 8, 1)]
void reference(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    float3 sum = 0;
    if (s.valid != 0)
    {
        uint2 cell = cellAt(s.pos);
        for (uint k = 0; k < cell.y; k++)
        {
            uint light = cellLights[cell.x + k];
            float3 e = lightAt(light, s.pos, s.normal);
            if (any(e > 0) && visible(s.pos, s.normal, lights[light].pos)) sum += e;
        }
    }
    filterA[i] = float4(sum / PI, 1);
}

[numthreads(8, 8, 1)]
void composite(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    float3 c = s.valid != 0 ? s.emissive + s.albedo * filterA[i].rgb : float3(0.004, 0.006, 0.012);
    c *= 6.0;                                        // exposure
    c = c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14); // ACES fit
    uint3 b = uint3(pow(saturate(c), 1.0 / 2.2) * 255.0 + 0.5);
    output[id.y * f.width + id.x] = b.r | (b.g << 8) | (b.b << 16) | 0xff000000;
}

// ---- Hybrid, built properly ----
// Full resolution: the 4 strongest lights with their own shadow rays (sharp, no noise).
// Half resolution: all the other lights (one shadow ray for the lot) plus one bounce,
// then denoised and scaled up along surface edges.

uint2 halfSize() { return uint2(f.width, f.height) / 2; }
uint halfIndex(uint2 p) { return ((p.y >> 3) * ((f.width / 2 + 7) >> 3) + (p.x >> 3)) * 64 + (p.y & 7) * 8 + (p.x & 7); }
// Which of its 2x2 full pixels a half pixel looks at this frame.
uint2 fullPixel(uint2 p)
{
    static const uint2 offsets[4] = { uint2(0, 0), uint2(1, 1), uint2(1, 0), uint2(0, 1) };
    return min(p * 2 + offsets[f.frameIndex & 3], uint2(f.width, f.height) - 1);
}

struct Top { uint light[4]; float score[4]; };
Top strongest(Surface s, uint2 cell)
{
    Top t = (Top)0;
    for (uint k = 0; k < cell.y; k++)
    {
        uint light = cellLights[cell.x + k];
        float lum = luminance(lightAt(light, s.pos, s.normal));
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

[numthreads(8, 8, 1)]
void hybridDirect(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    float3 sum = 0;
    if (s.valid != 0)
    {
        Top t = strongest(s, cellAt(s.pos));
        for (uint a = 0; a < 4; a++)
            if (t.score[a] > 0 && visible(s.pos, s.normal, lights[t.light[a]].pos)) sum += lightAt(t.light[a], s.pos, s.normal);
    }
    sharp[i] = float4(sum / PI, 1);
}

[numthreads(8, 8, 1)]
void hybridBounce(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= halfSize())) return;
    uint hi = halfIndex(id.xy);
    uint2 pixel = fullPixel(id.xy);
    Surface s = unpackSurface(gCur[pixelIndex(pixel)]);
    guideHalf[hi] = guide[pixelIndex(pixel)];
    float3 radiance = 0;
    if (s.valid != 0)
    {
        uint rng = seedFor(id.xy, 4);
        uint2 cell = cellAt(s.pos);
        Top t = strongest(s, cell);
        // One of the remaining lights, chosen by brightness, stands for all of them.
        float total = 0;
        uint pick = 0;
        float3 pickLight = 0;
        for (uint k = 0; k < cell.y; k++)
        {
            uint light = cellLights[cell.x + k];
            if (inTop(t, light)) continue;
            float3 e = lightAt(light, s.pos, s.normal);
            float lum = luminance(e);
            total += lum;
            if (lum > 0 && rnd(rng) * total < lum) { pick = light; pickLight = e; }
        }
        if (total > 0 && visible(s.pos, s.normal, lights[pick].pos))
            radiance = pickLight / luminance(pickLight) * total / PI;
        uint samples = tune(2) ? 2 : 1;
        float3 gi = 0;
        for (uint k = 0; k < samples; k++)
        {
            float x = rnd(rng), y = rnd(rng);
            if (tune(4))
            {
                // Spread directions evenly over neighbouring pixels and over frames.
                float n = float(f.frameIndex * samples + k);
                float2 at = float2(id.xy);
                x = frac(52.9829189 * frac(dot(at, float2(0.06711056, 0.00583715))) + n * 0.7548776662);
                y = frac(52.9829189 * frac(dot(at.yx + 17.0, float2(0.06711056, 0.00583715))) + n * 0.5698402910);
            }
            gi += bounceFrom(s, float2(x, y), rng);
        }
        radiance += gi / samples;
    }
    noisy[hi] = float4(radiance, 0);
}

[numthreads(8, 8, 1)]
void halfTemporal(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= halfSize())) return;
    uint hi = halfIndex(id.xy);
    Surface s = unpackSurface(gCur[pixelIndex(fullPixel(id.xy))]);
    float3 c = noisy[hi].rgb;
    float n = 1;
    uint h;
    if (s.valid != 0 && history(s, h))
    {
        float4 old = histPrev[halfIndex(min(uint2(s.prevPix) / 2, halfSize() - 1))];
        if (old.a > 0)
        {
            n = min(old.a + 1, tune(3) ? 96 : 32);
            c = lerp(old.rgb, c, 1.0 / n);
        }
    }
    histCur[hi] = float4(c, n);
    filterA[hi] = float4(c, n);
}

[numthreads(8, 8, 1)]
void halfAtrous(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= halfSize())) return;
    uint i = halfIndex(id.xy);
    int step = int(pc.stage & 0xff);
    bool fromA = (pc.stage & 0x100) == 0;
    float4 centre = fromA ? filterA[i] : filterB[i];
    float4 centreGuide = guideHalf[i];
    float3 normal = unpackNormal(asuint(centreGuide.w));
    float depth = length(centreGuide.xyz - f.eye.xyz);
    float3 sum = 0;
    float weight = 0;
    static const float kernel[3] = { 0.5, 0.25, 0.0625 };
    int reach = tune(1) ? 2 : 1;
    float middle = luminance(centre.rgb);
    if (tune(5))
    {
        // Judge neighbours against the local average, not against one noisy pixel.
        float total = middle, count = 1;
        for (int y = -1; y <= 1; y++)
            for (int x = -1; x <= 1; x++)
            {
                int2 q = int2(id.xy) + int2(x, y);
                if ((x == 0 && y == 0) || any(q < 0) || any(q >= int2(halfSize()))) continue;
                uint j = halfIndex(q);
                float4 o = guideHalf[j];
                if (asuint(o.w) == 0 || dot(normal, unpackNormal(asuint(o.w))) < 0.9) continue;
                total += luminance(fromA ? filterA[j].rgb : filterB[j].rgb);
                count += 1;
            }
        middle = total / count;
    }
    float tolerance = 4.0 / sqrt(max(centre.a, 1)) * (middle + 0.02);
    for (int y = -reach; y <= reach; y++)
        for (int x = -reach; x <= reach; x++)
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
void compositeHybrid(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    float3 c = float3(0.004, 0.006, 0.012);
    if (s.valid != 0)
    {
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
                w *= pow(saturate(dot(s.normal, unpackNormal(asuint(o.w)))), 32)
                   * exp(-abs(dot(o.xyz - s.pos, s.normal)) / (0.02 * s.depth + 0.02));
                sum += (pc.stage != 0 ? filterA[j].rgb : filterB[j].rgb) * w; // odd step counts end in B
                weight += w;
            }
        uint nearest = halfIndex(min(id.xy / 2, halfSize() - 1));
        float3 soft = weight > 1e-5 ? sum / weight : pc.stage != 0 ? filterA[nearest].rgb : filterB[nearest].rgb;
        c = s.emissive + s.albedo * (sharp[i].rgb + soft);
    }
    c *= 6.0;
    c = c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14);
    uint3 b = uint3(pow(saturate(c), 1.0 / 2.2) * 255.0 + 0.5);
    output[id.y * f.width + id.x] = b.r | (b.g << 8) | (b.b << 16) | 0xff000000;
}

// Ground truth with one bounce: exact direct light plus many averaged bounce samples.
[numthreads(8, 8, 1)]
void referenceGi(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    uint i = pixelIndex(id.xy);
    Surface s = unpackSurface(gCur[i]);
    float3 sum = 0;
    if (s.valid != 0)
    {
        uint2 cell = cellAt(s.pos);
        for (uint k = 0; k < cell.y; k++)
        {
            uint light = cellLights[cell.x + k];
            float3 e = lightAt(light, s.pos, s.normal);
            if (any(e > 0) && visible(s.pos, s.normal, lights[light].pos)) sum += e;
        }
        uint rng = seedFor(id.xy, 5);
        sum = sum / PI + bounce(s, rng);
    }
    filterB[i] = pc.stage == 0 ? float4(sum, 1) : float4(filterB[i].rgb + sum, 1);
    filterA[i] = float4(filterB[i].rgb / (pc.stage + 1), 1);
}
