// What a pixel shows of its surface, as the passes after `surfaces` read it.
//
//   colour  Rgba8        square root of the linear colour, so the dark steps are fine; roughness
//   normal  R32Uint      the way it faces in the world, folded onto a square, 16 bits each way
//   extra   Rgba8        metal; how open to the sky; 1 when unlit
//   glow    Rgba16Float  light it gives off

uint pack_normal(float3 n)
{
    n /= abs(n.x) + abs(n.y) + abs(n.z);
    float2 p = n.z >= 0 ? n.xy : (1 - abs(n.yx)) * select(n.xy >= 0, 1.0, -1.0);
    uint2 q = uint2(round(saturate(p * 0.5 + 0.5) * 65535));
    return q.x | (q.y << 16);
}

float3 unpack_normal(uint packed)
{
    float2 p = float2(packed & 0xffff, packed >> 16) / 65535 * 2 - 1;
    float3 n = float3(p, 1 - abs(p.x) - abs(p.y));
    float under = saturate(-n.z);
    n.xy -= select(n.xy >= 0, under, -under);
    return normalize(n);
}
