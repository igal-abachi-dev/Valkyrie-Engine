// A ray for each x, straight along z. Writes 1 + the instance's id where it hits, else 0.
struct Constants
{
    uint scene;
    uint hits;
    uint count;
};
ConstantBuffer<Constants> c : register(b0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= c.count)
        return;
    RaytracingAccelerationStructure scene = ResourceDescriptorHeap[c.scene];
    RWStructuredBuffer<uint> hits = ResourceDescriptorHeap[c.hits];
    RayDesc ray;
    ray.Origin = float3((float)id.x, 0.25, -1);
    ray.Direction = float3(0, 0, 1);
    ray.TMin = 0;
    ray.TMax = 10;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> query;
    query.TraceRayInline(scene, 0, 0xff, ray);
    query.Proceed();
    bool hit = query.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    hits[id.x] = hit ? 1 + query.CommittedInstanceID() : 0;
}
