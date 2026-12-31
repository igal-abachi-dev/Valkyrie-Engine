struct Constants
{
    uint numbers;
    uint count;
};
ConstantBuffer<Constants> c : register(b0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= c.count)
        return;
    RWStructuredBuffer<uint> numbers = ResourceDescriptorHeap[c.numbers];
    numbers[id.x] *= 2;
}
