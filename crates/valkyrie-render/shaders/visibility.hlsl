// Which instance and triangle is seen at each pixel, drawn with mesh shaders. Clusters outside
// the view, facing wholly away or hidden are left out. Hidden is judged against the depth of the
// frame before; what that judged wrongly is drawn by a second pass against the depth of this
// frame. Also the motion of each pixel, from the two IDs.
//
// Places are relative to this frame's eye. Depth is reversed: near / distance along the view.

#include "common.hlsli"
#include "cut.hlsli"

struct Constants
{
    uint frame;    // the buffer holding one Frame
    uint instance; // or the pyramid level being built
    uint phase;    // 0 first, 1 again
};
ConstantBuffer<Constants> c : register(b0);

Frame frame()
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    return frames[0];
}

// ---- Leaving out ----

bool outside(Frame f, float3 centre, float radius)
{
    for (uint p = 0; p < 5; p++)
        if (dot(f.planes[p].xyz, centre - f.view.eye.xyz) + f.planes[p].w < -radius)
            return true;
    return false;
}

// Whether the box, placed by `rows`, lies wholly behind what the pyramid holds, seen from `view`.
bool hidden(Frame f, View view, uint pyramid, float4 rows[3], float3 centre, float3 halves)
{
    float2 low = 1e30, high = -1e30;
    float closest = 1e30;
    for (uint corner = 0; corner < 8; corner++)
    {
        float3 sign = float3((corner & 1) ? 1 : -1, (corner & 2) ? 1 : -1, (corner & 4) ? 1 : -1);
        float4 p = project(view, place(rows, centre + sign * halves), f.near_plane);
        // Reaching behind the eye: judged as seen.
        if (p.w <= f.near_plane)
            return false;
        float2 at = float2(p.x / p.w, -p.y / p.w) * 0.5 + 0.5;
        low = min(low, at);
        high = max(high, at);
        closest = min(closest, p.w);
    }
    if (any(high < 0) || any(low > 1))
        return false; // Outside that view, it has no depth to be judged by.
    int2 size = int2(f.width, f.height);
    int2 first = clamp(int2(floor(low * size)), int2(0, 0), size - 1);
    int2 last = clamp(int2(floor(high * size)), int2(0, 0), size - 1);
    // Level l has a texel for 2^(l+1) pixels a side. Take the first where the box covers at most
    // two texels each way.
    uint level = 0;
    while (level + 1 < f.pyramid_levels
           && any((last >> (level + 1)) - (first >> (level + 1)) > 1))
        level++;
    uint4 l = f.pyramid[level];
    int2 a = first >> (level + 1);
    int2 b = last >> (level + 1);
    StructuredBuffer<float> depths = ResourceDescriptorHeap[pyramid];
    float farthest = 1;
    for (int y = a.y; y <= b.y; y++)
        for (int x = a.x; x <= b.x; x++)
            farthest = min(farthest, depths[l.x + min(y, int(l.z) - 1) * l.y + min(x, int(l.y) - 1)]);
    return f.near_plane / closest < farthest;
}

struct Payload
{
    uint instance;
    uint cluster[32];
};
groupshared Payload payload;
groupshared uint chosen;

[numthreads(32, 1, 1)]
void amplify(uint3 group : SV_GroupID, uint3 lane : SV_GroupThreadID, uint index : SV_GroupIndex)
{
    if (index == 0)
    {
        chosen = 0;
        payload.instance = c.instance;
    }
    GroupMemoryBarrierWithGroupSync();
    Frame f = frame();
    StructuredBuffer<Placed> instances = ResourceDescriptorHeap[f.instances];
    Placed instance = instances[c.instance];
    uint at = group.x * 32 + lane.x;
    if (at < instance.cluster_count)
    {
        StructuredBuffer<Cluster> clusters = ResourceDescriptorHeap[f.clusters];
        uint number = instance.cluster_first + at;
        Cluster cluster = clusters[number];
        float3 centre = place(instance.rows, cluster.centre);
        float radius = cluster.radius * instance.largest_scale;
        bool drawn = !outside(f, centre, radius);
        if (drawn && cluster.cutoff < 1.5 && instance.flags == 0)
        {
            // Only turned and evenly sized: the axis goes as a direction does.
            float3 axis = normalize(float3(dot(instance.rows[0].xyz, cluster.axis),
                                           dot(instance.rows[1].xyz, cluster.axis),
                                           dot(instance.rows[2].xyz, cluster.axis)));
            float3 to = centre - f.view.eye.xyz;
            drawn = dot(to, axis) < cluster.cutoff * length(to) + radius;
        }
        if (drawn && f.occlusion != 0)
        {
            bool before = f.has_history != 0
                && hidden(f, f.previous, f.pyramid_before, instance.previous, cluster.centre, cluster.halves);
            if (c.phase == 0)
                drawn = !before;
            else
                drawn = before && !hidden(f, f.view, f.pyramid_now, instance.rows, cluster.centre, cluster.halves);
        }
        else if (c.phase != 0)
            drawn = false;
        if (drawn)
        {
            uint slot;
            InterlockedAdd(chosen, 1, slot);
            payload.cluster[slot] = number;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (index == 0)
    {
        RWByteAddressBuffer counts = ResourceDescriptorHeap[f.counts];
        counts.InterlockedAdd(c.phase * 4, chosen);
    }
    DispatchMesh(chosen, 1, 1, payload);
}

// ---- Drawing ----

struct Corner
{
    float4 position : SV_Position;
};

struct Triangle
{
    nointerpolation uint instance : INSTANCE;
    nointerpolation uint triangle_number : TRIANGLE;
};

[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void mesh(uint3 group : SV_GroupID, uint index : SV_GroupIndex, in payload Payload p,
          out vertices Corner corners[64], out indices uint3 triangles[124], out primitives Triangle names[124])
{
    Frame f = frame();
    StructuredBuffer<Cluster> clusters = ResourceDescriptorHeap[f.clusters];
    StructuredBuffer<Placed> instances = ResourceDescriptorHeap[f.instances];
    StructuredBuffer<uint> cluster_vertices = ResourceDescriptorHeap[f.cluster_vertices];
    StructuredBuffer<uint> cluster_triangles = ResourceDescriptorHeap[f.cluster_triangles];
    StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[f.vertices];
    Cluster cluster = clusters[p.cluster[group.x]];
    Placed instance = instances[p.instance];
    SetMeshOutputCounts(cluster.vertex_count, cluster.triangle_count);
    for (uint i = index; i < cluster.vertex_count; i += 32)
    {
        float3 local = vertices[cluster_vertices[cluster.vertex_first + i]].position;
        corners[i].position = project(f.view, place(instance.rows, local), f.near_plane);
    }
    for (uint i = index; i < cluster.triangle_count; i += 32)
    {
        uint t = cluster_triangles[cluster.triangle_first + i];
        triangles[i] = uint3(t & 255, (t >> 8) & 255, (t >> 16) & 255);
        names[i].instance = p.instance + 1;
        names[i].triangle_number = cluster.triangle_first + i;
    }
}

uint2 pixel(Corner corner, Triangle name) : SV_Target
{
    return uint2(name.instance, name.triangle_number);
}

// The same for a cut-out: nothing is drawn where its texture has a hole.
uint2 pixel_cut(Corner corner, Triangle name) : SV_Target
{
    Frame f = frame();
    StructuredBuffer<Placed> instances = ResourceDescriptorHeap[f.instances];
    StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[f.vertices];
    StructuredBuffer<uint> indices = ResourceDescriptorHeap[f.indices];
    Placed instance = instances[name.instance - 1];
    Vertex v[3];
    float3 world[3];
    for (uint k = 0; k < 3; k++)
    {
        v[k] = vertices[indices[name.triangle_number * 3 + k]];
        world[k] = place(instance.rows, v[k].position);
    }
    // Where the pixel's ray meets the triangle's plane, as shares of its two edges. The pixels
    // beside it do the same, which tells how small a size of the texture to read.
    float3 ray = ray_through(f.view, uint2(corner.position.xy), uint2(f.width, f.height));
    float3 e1 = world[1] - world[0], e2 = world[2] - world[0];
    float3 q = cross(ray, e2);
    float det = dot(e1, q);
    det = abs(det) < 1e-20 ? 1e-20 : det;
    float3 from = f.view.eye.xyz - world[0];
    float2 at = float2(dot(from, q), dot(ray, cross(from, e1))) / det;
    Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(instance.cut)];
    clip(map.Sample(anywhere, cut_uv(instance, v[0], v[1], v[2], at)).a - 0.5);
    return uint2(name.instance, name.triangle_number);
}

// ---- The depth pyramid: each texel holds the farthest depth under it ----

struct PyramidConstants
{
    uint frame;
    uint level;
    uint depth;   // read at level 0
    uint pyramid; // written; level above read from it
};
ConstantBuffer<PyramidConstants> p : register(b0);

[numthreads(8, 8, 1)]
void reduce(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[p.frame];
    Frame f = frames[0];
    uint4 to = f.pyramid[p.level];
    if (id.x >= to.y || id.y >= to.z)
        return;
    RWStructuredBuffer<float> depths = ResourceDescriptorHeap[p.pyramid];
    float farthest = 1;
    for (uint y = 0; y < 2; y++)
        for (uint x = 0; x < 2; x++)
        {
            uint2 from = id.xy * 2 + uint2(x, y);
            if (p.level == 0)
            {
                Texture2D<float> depth = ResourceDescriptorHeap[p.depth];
                farthest = min(farthest, depth[min(from, uint2(f.width - 1, f.height - 1))]);
            }
            else
            {
                uint4 below = f.pyramid[p.level - 1];
                from = min(from, uint2(below.y - 1, below.z - 1));
                farthest = min(farthest, depths[below.x + from.y * below.y + from.x]);
            }
        }
    depths[to.x + id.y * to.y + id.x] = farthest;
}

// ---- Motion: how many pixels back each pixel's surface was last frame ----

struct MotionConstants
{
    uint frame;
    uint ids;
    uint motion;
    uint indices;
};
ConstantBuffer<MotionConstants> m : register(b0);

[numthreads(8, 8, 1)]
void motion(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[m.frame];
    Frame f = frames[0];
    if (id.x >= f.width || id.y >= f.height)
        return;
    Texture2D<uint2> ids = ResourceDescriptorHeap[m.ids];
    RWTexture2D<float2> out_motion = ResourceDescriptorHeap[m.motion];
    float2 size = float2(f.width, f.height);
    float3 ray = ray_through(f.view, id.xy, uint2(f.width, f.height));
    uint2 seen = ids[id.xy];
    float3 before;
    if (seen.x == 0)
    {
        // The sky is infinitely far: only the turning of the eye moves it.
        before = f.previous.eye.xyz + ray;
    }
    else
    {
        StructuredBuffer<Placed> instances = ResourceDescriptorHeap[f.instances];
        StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[f.vertices];
        StructuredBuffer<uint> indices = ResourceDescriptorHeap[m.indices];
        Placed instance = instances[seen.x - 1];
        float3 local[3], world[3];
        for (uint k = 0; k < 3; k++)
        {
            local[k] = vertices[indices[seen.y * 3 + k]].position;
            world[k] = place(instance.rows, local[k]);
        }
        // Where the pixel's ray meets the triangle, as weights of its corners.
        float3 e1 = world[1] - world[0], e2 = world[2] - world[0];
        float3 q = cross(ray, e2);
        float det = dot(e1, q);
        float u = 0, v = 0;
        if (abs(det) > 1e-20)
        {
            float3 s = f.view.eye.xyz - world[0];
            u = dot(s, q) / det;
            v = dot(ray, cross(s, e1)) / det;
        }
        before = place(instance.previous, local[0] + u * (local[1] - local[0]) + v * (local[2] - local[0]));
    }
    float4 then = project(f.previous, before, f.near_plane);
    float2 pixels = 0;
    if (then.w > 0)
    {
        float2 at = float2(then.x / then.w, -then.y / then.w) * 0.5 + 0.5;
        pixels = at * size - (float2(id.xy) + 0.5);
    }
    out_motion[id.xy] = pixels;
}
