// Draws one triangle a group, from corners in a buffer: x, y in clip space and a depth.
struct Constants
{
    uint corners;
    uint first;
    uint id;
};
ConstantBuffer<Constants> c : register(b0);

struct Vertex
{
    float4 position : SV_Position;
};

[outputtopology("triangle")]
[numthreads(1, 1, 1)]
void mesh(uint3 group : SV_GroupID, out vertices Vertex vertices[3], out indices uint3 triangles[1])
{
    StructuredBuffer<float3> corners = ResourceDescriptorHeap[c.corners];
    SetMeshOutputCounts(3, 1);
    for (uint i = 0; i < 3; i++)
    {
        float3 corner = corners[c.first + group.x * 3 + i];
        vertices[i].position = float4(corner.xy, corner.z, 1);
    }
    triangles[0] = uint3(0, 1, 2);
}

uint pixel() : SV_Target
{
    return c.id;
}
