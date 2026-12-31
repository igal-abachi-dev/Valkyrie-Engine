// The grid of cells in front of the eye that thick air is lit in, and how the picture reads it.
// A cell covers a part of the screen and a stretch of depth; the stretches grow with distance.

static const uint3 AIR = uint3(160, 90, 48);
static const float AIR_NEAR = 0.3; // where the first stretch ends is a little past this
static const float AIR_FAR = 128;  // beyond it the plain haze takes over
static const uint NO_AIR = 0xffffffff;

// The depth, along the middle of the view, at `slice` stretches from the near end.
float air_depth(float slice)
{
    return AIR_NEAR * pow(AIR_FAR / AIR_NEAR, slice / AIR.z);
}

float air_slice(float depth)
{
    return log(max(depth, AIR_NEAR) / AIR_NEAR) / log(AIR_FAR / AIR_NEAR) * AIR.z;
}

uint air_index(uint3 cell)
{
    return (cell.z * AIR.y + cell.y) * AIR.x + cell.x;
}

// The light of the air (rgb) and the share that comes through it (a) from the eye to `depth`,
// in the column at `column`. Each entry holds the sum up to the far end of its stretch.
float4 air_column(StructuredBuffer<float4> sums, uint2 column, float depth)
{
    float first = air_depth(1);
    if (depth <= first)
        return lerp(float4(0, 0, 0, 1), sums[air_index(uint3(column, 0))], saturate(depth / first));
    float at = min(air_slice(depth) - 1, AIR.z - 1.0);
    uint low = uint(at);
    uint high = min(low + 1, AIR.z - 1);
    return lerp(sums[air_index(uint3(column, low))], sums[air_index(uint3(column, high))], at - low);
}

// The same at a point of the screen, `uv` from 0 to 1, between the four columns around it.
float4 air_between(StructuredBuffer<float4> sums, float2 uv, float depth)
{
    float2 at = clamp(uv * AIR.xy - 0.5, 0, float2(AIR.xy) - 1);
    uint2 base = uint2(at), next = min(base + 1, AIR.xy - 1);
    float2 t = at - base;
    float4 top = lerp(air_column(sums, base, depth), air_column(sums, uint2(next.x, base.y), depth), t.x);
    float4 bottom = lerp(air_column(sums, uint2(base.x, next.y), depth), air_column(sums, next, depth), t.x);
    return lerp(top, bottom, t.y);
}

// What a surface or the sky at `depth` shows through the air: `seen` is its own light, and
// `solid` is false for the sky, which has its haze already.
float3 through_air(Frame f, Scene s, Texture2D<float4> dome, float2 uv, float3 ray, float depth, float3 seen, bool solid)
{
    float3 direction = normalize(ray);
    float4 near = float4(0, 0, 0, 1);
    float from = 0;
    // Thick air has been lit cell by cell as far as the grid goes.
    if (s.air != NO_AIR)
    {
        StructuredBuffer<float4> sums = ResourceDescriptorHeap[s.air];
        near = air_between(sums, uv, min(depth, AIR_FAR));
        from = min(depth, AIR_FAR);
    }
    if (solid)
    {
        float clear = clear_air(s.fog, s.eye_world.y + ray.y * from, direction, (depth - from) * length(ray));
        seen = lerp(haze_at(dome, direction), seen, clear);
    }
    return seen * near.a + near.rgb;
}
