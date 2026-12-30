// Spike 8: who is visible at each pixel? Ray query against rasterisation with mesh
// shaders, both writing (chunk, triangle) per pixel.

struct Frame
{
    float4 eye, right, up, forward;   // right/up are scaled by the field of view
    float4 planes[5];                 // frustum: xyz normal pointing inwards, w offset
    uint width, height, occlusion, hizLevels;
    float nearPlane, pad0, pad1, pad2;
    uint4 hiz[14];                    // offset, width, height of each level
};
struct Draw { uint chunk, meshlets, level, pad; };
struct Meshlet { float3 centre; float radius; uint vertexFirst, triangleFirst, vertexCount, triangleCount; };

ConstantBuffer<Frame> f : register(b0);
ConstantBuffer<Draw> draw : register(b1);

// ---- Ray query ----

RaytracingAccelerationStructure scene : register(t0);
RWStructuredBuffer<uint2> ids : register(u0);

[numthreads(8, 8, 1)]
void trace(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= f.width || id.y >= f.height) return;
    float2 uv = (float2(id.xy) + 0.5) / float2(f.width, f.height) * 2.0 - 1.0;
    RayDesc ray;
    ray.Origin = f.eye.xyz;
    ray.Direction = normalize(f.forward.xyz + uv.x * f.right.xyz - uv.y * f.up.xyz);
    ray.TMin = 0.1;
    ray.TMax = 4000;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0xff, ray);
    while (q.Proceed()) {}
    bool hit = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    ids[id.y * f.width + id.x] = hit ? uint2(q.CommittedInstanceID() + 1, q.CommittedPrimitiveIndex()) : uint2(0, 0);
}

// ---- Rasteriser ----

StructuredBuffer<Meshlet> meshlets : register(t1);
StructuredBuffer<uint> meshletVertices : register(t2);
StructuredBuffer<uint> meshletTriangles : register(t3);   // three 8-bit local indices
StructuredBuffer<float3> positions : register(t4);
RWStructuredBuffer<float> hiz : register(u1);             // farthest depth, reverse Z

struct Payload { uint meshlet[32]; };
groupshared Payload payload;
groupshared uint visibleCount;

// Projection that matches the ray directions above; depth is near / distance.
float4 project(float3 world)
{
    float3 d = world - f.eye.xyz;
    return float4(dot(d, f.right.xyz) / dot(f.right.xyz, f.right.xyz),
                  dot(d, f.up.xyz) / dot(f.up.xyz, f.up.xyz), f.nearPlane, dot(d, f.forward.xyz));
}

bool occluded(float3 centre, float radius)
{
    float4 c = project(centre);
    float closest = c.w - radius;
    if (closest <= f.nearPlane) return false;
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
    uint m = group.x * 32 + lane.x;
    if (m < draw.meshlets)
    {
        Meshlet let = meshlets[m];
        bool visible = true;
        for (uint p = 0; p < 5; p++)
            if (dot(f.planes[p].xyz, let.centre) + f.planes[p].w < -let.radius) visible = false;
        if (visible && f.occlusion != 0 && occluded(let.centre, let.radius)) visible = false;
        if (visible)
        {
            uint slot;
            InterlockedAdd(visibleCount, 1, slot);
            payload.meshlet[slot] = m;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    DispatchMesh(visibleCount, 1, 1, payload);
}

struct Vertex { float4 position : SV_Position; };
struct Primitive { uint triangleId : SV_PrimitiveID; };

[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void mesh(uint3 group : SV_GroupID, uint index : SV_GroupIndex, in payload Payload p,
          out vertices Vertex v[64], out indices uint3 tris[124], out primitives Primitive prims[124])
{
    Meshlet m = meshlets[p.meshlet[group.x]];
    SetMeshOutputCounts(m.vertexCount, m.triangleCount);
    for (uint i = index; i < m.vertexCount; i += 32)
        v[i].position = project(positions[meshletVertices[m.vertexFirst + i]]);
    for (uint i = index; i < m.triangleCount; i += 32)
    {
        uint t = meshletTriangles[m.triangleFirst + i];
        tris[i] = uint3(t & 255, (t >> 8) & 255, (t >> 16) & 255);
        prims[i].triangleId = m.triangleFirst + i; // meshlets keep the triangle order
    }
}

uint2 pixel(Vertex v, uint triangleId : SV_PrimitiveID) : SV_Target
{
    return uint2(draw.chunk + 1, triangleId);
}

// ---- Depth pyramid, for occlusion culling next frame ----

Texture2D<float> depth : register(t5);

[numthreads(8, 8, 1)]
void reduce(uint3 id : SV_DispatchThreadID)
{
    uint4 to = f.hiz[draw.level];
    if (id.x >= to.y || id.y >= to.z) return;
    float farthest = 1;
    for (uint y = 0; y < 2; y++)
        for (uint x = 0; x < 2; x++)
        {
            uint2 p = id.xy * 2 + uint2(x, y);
            if (draw.level == 0)
                farthest = min(farthest, depth[min(p, uint2(f.width - 1, f.height - 1))]);
            else
            {
                uint4 from = f.hiz[draw.level - 1];
                p = min(p, uint2(from.y - 1, from.z - 1));
                farthest = min(farthest, hiz[from.x + p.y * from.y + p.x]);
            }
        }
    hiz[to.x + id.y * to.y + id.x] = farthest;
}
