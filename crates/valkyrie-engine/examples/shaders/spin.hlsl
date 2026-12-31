// Keeps the graphics card busy for a chosen time.
struct Constants
{
    uint into;
    uint turns;
};
ConstantBuffer<Constants> c : register(b0);

[numthreads(64, 1, 1)]
void spin(uint3 id : SV_DispatchThreadID)
{
    float x = id.x;
    for (uint i = 0; i < c.turns; i++)
        x = frac(x * 1.0001 + 0.37);
    RWStructuredBuffer<float> into = ResourceDescriptorHeap[c.into];
    into[id.x] = x;
}
