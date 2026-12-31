// Three small passes: fill a texture with a number, add one into another, and sum a texture.
struct Constants
{
    uint from;
    uint into;
    uint value;
    uint also;
};
ConstantBuffer<Constants> c : register(b0);

[numthreads(8, 8, 1)]
void fill(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<uint> into = ResourceDescriptorHeap[c.into];
    into[id.xy] = c.value;
}

[numthreads(8, 8, 1)]
void add(uint3 id : SV_DispatchThreadID)
{
    Texture2D<uint> from = ResourceDescriptorHeap[c.from];
    RWTexture2D<uint> into = ResourceDescriptorHeap[c.into];
    into[id.xy] = from[id.xy] + c.value;
}

[numthreads(8, 8, 1)]
void sum(uint3 id : SV_DispatchThreadID)
{
    Texture2D<uint> from = ResourceDescriptorHeap[c.from];
    RWByteAddressBuffer into = ResourceDescriptorHeap[c.into];
    into.InterlockedAdd(c.also * 4, from[id.xy]);
}

// One triangle over the whole target, holding `value`.
struct Covered
{
    float4 position : SV_Position;
};

[outputtopology("triangle")]
[numthreads(1, 1, 1)]
void cover(out vertices Covered vertices[3], out indices uint3 triangles[1])
{
    SetMeshOutputCounts(3, 1);
    for (uint i = 0; i < 3; i++)
        vertices[i].position = float4((i == 1) ? 3 : -1, (i == 2) ? 3 : -1, 0.5, 1);
    triangles[0] = uint3(0, 2, 1);
}

uint flat_value() : SV_Target
{
    return c.value;
}
