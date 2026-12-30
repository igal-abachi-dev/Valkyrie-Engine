// Spike 6 view: one primary ray and one moon shadow ray per pixel. Also counts
// downward rays that hit nothing, which would be a hole in the world.
struct Frame { float4 eye, right, up, forward; uint width, height, pad0, pad1; };
struct Slot { uint vertexOffset, indexOffset, materialOffset, pad; }; // byte offsets

ConstantBuffer<Frame> f : register(b0);
RaytracingAccelerationStructure scene : register(t0);
ByteAddressBuffer detail : register(t1);
ByteAddressBuffer proxy : register(t2);
StructuredBuffer<Slot> detailSlots : register(t3);
StructuredBuffer<Slot> proxySlots : register(t4);
ByteAddressBuffer payload : register(t5);
RWStructuredBuffer<uint> output : register(u0);
RWStructuredBuffer<uint> counters : register(u1); // holes, detail pixels, proxy pixels

groupshared uint holes, detailPixels, proxyPixels;

static const uint PROXY = 0x800000;

void shade(uint2 id)
{
    float2 uv = (float2(id) + 0.5) / float2(f.width, f.height) * 2.0 - 1.0;
    RayDesc ray;
    ray.Origin = f.eye.xyz;
    ray.Direction = normalize(f.forward.xyz + uv.x * f.right.xyz - uv.y * f.up.xyz);
    ray.TMin = 0.05;
    ray.TMax = 4000;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0xff, ray);
    while (q.Proceed()) {}
    float3 colour = float3(0.02, 0.03, 0.06);
    if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
    {
        uint id24 = q.CommittedInstanceID();
        bool isProxy = (id24 & PROXY) != 0;
        uint slot = id24 & (PROXY - 1);
        Slot s;
        if (isProxy) s = proxySlots[slot]; else s = detailSlots[slot];
        uint tri = q.CommittedPrimitiveIndex();
        uint3 i;
        float3 a, b, c;
        uint material;
        if (isProxy)
        {
            i = proxy.Load3(s.indexOffset + tri * 12);
            a = asfloat(proxy.Load3(s.vertexOffset + i.x * 12));
            b = asfloat(proxy.Load3(s.vertexOffset + i.y * 12));
            c = asfloat(proxy.Load3(s.vertexOffset + i.z * 12));
            material = proxy.Load(s.materialOffset + tri * 4);
            InterlockedAdd(proxyPixels, 1);
        }
        else
        {
            i = detail.Load3(s.indexOffset + tri * 12);
            a = asfloat(detail.Load3(s.vertexOffset + i.x * 12));
            b = asfloat(detail.Load3(s.vertexOffset + i.y * 12));
            c = asfloat(detail.Load3(s.vertexOffset + i.z * 12));
            material = detail.Load(s.materialOffset + tri * 4);
            InterlockedAdd(detailPixels, 1);
        }
        float3 n = normalize(cross(b - a, c - a));
        if (dot(n, ray.Direction) > 0) n = -n;
        float3 albedo = material == 0 ? 0.25 : material == 1 ? 0.12 : material == 3 ? 0.35 : float3(0.55, 0.5, 0.42);
        float3 p = ray.Origin + ray.Direction * q.CommittedRayT();
        // Read the streamed "texture" so it is really used.
        if (!isProxy) albedo *= 0.9 + 0.2 * float(payload.Load((slot * 65536u + (tri & 16383u)) * 4) & 255) / 255.0;
        float3 moon = normalize(float3(0.4, 0.8, 0.3));
        RayDesc shadow;
        shadow.Origin = p + n * 0.05;
        shadow.Direction = moon;
        shadow.TMin = 0.02;
        shadow.TMax = 600;
        RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> sq;
        sq.TraceRayInline(scene, RAY_FLAG_NONE, 0xff, shadow);
        while (sq.Proceed()) {}
        float lit = sq.CommittedStatus() == COMMITTED_NOTHING ? saturate(dot(n, moon)) : 0;
        colour = albedo * (0.25 + 0.8 * lit) * exp(-q.CommittedRayT() * 0.0006);
    }
    else if (ray.Direction.y < -0.02)
    {
        // Only a hole if the ray should have met ground inside the map.
        float2 ground = ray.Origin.xz - ray.Direction.xz * (ray.Origin.y / ray.Direction.y);
        if (all(abs(ground) < 1020))
        {
            InterlockedAdd(holes, 1);
            colour = float3(1, 0, 1);
        }
    }
    uint3 rgb = uint3(pow(saturate(colour), 1.0 / 2.2) * 255.0 + 0.5);
    output[id.y * f.width + id.x] = rgb.r | (rgb.g << 8) | (rgb.b << 16) | 0xff000000;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex)
{
    if (index == 0) { holes = 0; detailPixels = 0; proxyPixels = 0; }
    GroupMemoryBarrierWithGroupSync();
    if (id.x < f.width && id.y < f.height) shade(id.xy);
    GroupMemoryBarrierWithGroupSync();
    if (index == 0)
    {
        InterlockedAdd(counters[0], holes);
        InterlockedAdd(counters[1], detailPixels);
        InterlockedAdd(counters[2], proxyPixels);
    }
}
