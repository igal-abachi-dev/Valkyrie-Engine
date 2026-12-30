// One primary ray per pixel with a ray query. The counters let two
// acceleration structure paths be checked against each other.
struct Camera { float4 eye; float4 right; float4 up; float4 forward; uint width; uint height; uint pad0; uint pad1; };

[[vk::push_constant]] ConstantBuffer<Camera> cam : register(b0);
[[vk::binding(0, 0)]] RaytracingAccelerationStructure scene : register(t0);
[[vk::binding(1, 0)]] RWStructuredBuffer<uint> stats : register(u0);

// Summed per thread group, so the global counters are not contended.
groupshared uint group_hits, group_t, group_id;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex)
{
    if (index == 0) { group_hits = 0; group_t = 0; group_id = 0; }
    GroupMemoryBarrierWithGroupSync();
    trace(id);
    GroupMemoryBarrierWithGroupSync();
    if (index == 0)
    {
        InterlockedAdd(stats[0], group_hits);
        InterlockedAdd(stats[1], group_t);
        InterlockedAdd(stats[2], group_id);
    }
}

void trace(uint3 id)
{
    if (id.x >= cam.width || id.y >= cam.height) return;
    float2 uv = (float2(id.xy) + 0.5) / float2(cam.width, cam.height) * 2.0 - 1.0;
    RayDesc ray;
    ray.Origin = cam.eye.xyz;
    ray.Direction = normalize(cam.forward.xyz + uv.x * cam.right.xyz - uv.y * cam.up.xyz);
    ray.TMin = 0.01;
    ray.TMax = 1000.0;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0xff, ray);
    while (q.Proceed()) {}
    if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
    {
        InterlockedAdd(group_hits, 1);
        InterlockedAdd(group_t, uint(q.CommittedRayT() * 16.0));
        InterlockedAdd(group_id, q.CommittedInstanceID());
    }
}
