// Whether a cut-out surface, such as leaves or a wire fence, is solid where a ray or a pixel
// meets it: the fourth byte of its colour map says.

// Include common.hlsli first: `Placed`, `Vertex` and `place` come from there.

SamplerState anywhere : register(s0);

// The heap indices of the placed instances, the vertices, the indices and each instance's first
// index. Each entry point that sends rays sets it from its `Scene`; unset, cut-outs stop rays
// as solid things do.
static uint4 holes = 0xffffffff;

// Where on its texture a point of a triangle lies, `at` as shares of its two edges from `a`.
// With a tile size the texture lies flat against the face, along the thing's own axes, as
// `uv_of` in surfaces.hlsl has it.
float2 cut_uv(Placed p, Vertex a, Vertex b, Vertex c, float2 at)
{
    if (p.cut_tile == 0)
        return a.uv + at.x * (b.uv - a.uv) + at.y * (c.uv - a.uv);
    float3 size;
    for (uint k = 0; k < 3; k++)
        size[k] = length(float3(p.rows[0][k], p.rows[1][k], p.rows[2][k]));
    float3 first = a.position * size;
    float3 e1 = b.position * size - first, e2 = c.position * size - first;
    float3 local = (first + at.x * e1 + at.y * e2) / p.cut_tile;
    float3 way = abs(cross(e1, e2));
    return way.y >= max(way.x, way.z) ? local.xz : way.x >= way.z ? float2(-local.z, -local.y)
                                                                  : float2(local.x, -local.y);
}

// What a ray query asks of a triangle that may have holes.
bool solid_at(uint number, uint primitive, float2 at)
{
    if (holes.x == 0xffffffff)
        return true;
    StructuredBuffer<Placed> placed = ResourceDescriptorHeap[NonUniformResourceIndex(holes.x)];
    Placed p = placed[number];
    if (p.cut == 0xffffffff)
        return true;
    StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[holes.y];
    StructuredBuffer<uint> indices = ResourceDescriptorHeap[holes.z];
    StructuredBuffer<uint2> first = ResourceDescriptorHeap[holes.w];
    uint corner = first[number].x + primitive * 3;
    float2 uv = cut_uv(p, vertices[indices[corner]], vertices[indices[corner + 1]], vertices[indices[corner + 2]], at);
    Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(p.cut)];
    return map.SampleLevel(anywhere, uv, 0).a >= 0.5;
}

// Runs a ray query to its end, letting it through the holes it meets.
#define THROUGH_HOLES(query)                                                                   \
    while (query.Proceed())                                                                    \
        if (solid_at(query.CandidateInstanceID(), query.CandidatePrimitiveIndex(),             \
                     query.CandidateTriangleBarycentrics()))                                   \
        query.CommitNonOpaqueTriangleHit()
