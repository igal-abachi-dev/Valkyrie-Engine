// Turns the visibility buffer into a picture to look at: lit by one sun, or showing depth, the
// way surfaces face, which object is where, or the triangles.

#include "common.hlsli"

struct Constants
{
    uint frame;
    uint instances;
    uint vertices;
    uint indices;
    uint ids;
    uint depth;
    uint paints; // per instance: red, green, blue and, in w, the key's bits
    uint into;
    uint look;   // 0 lit, 1 depth, 2 normal, 3 object, 4 wireframe
};
ConstantBuffer<Constants> c : register(b0);

static const float3 SUN = float3(0.42, 0.82, 0.39); // towards the sun
static const float3 SKY = float3(0.45, 0.62, 0.85);

float3 encode(float3 linear_colour)
{
    float3 v = saturate(linear_colour);
    return select(v <= 0.0031308, v * 12.92, 1.055 * pow(v, 1.0 / 2.4) - 0.055);
}

// A colour of its own for each key, never dark.
float3 colour_of(uint key)
{
    uint h = key * 2654435761u;
    h ^= h >> 15;
    h *= 2246822519u;
    h ^= h >> 13;
    return 0.25 + 0.75 * float3(h & 255, (h >> 8) & 255, (h >> 16) & 255) / 255.0;
}

[numthreads(8, 8, 1)]
void paint(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    Frame f = frames[0];
    if (id.x >= f.width || id.y >= f.height)
        return;
    Texture2D<uint2> ids = ResourceDescriptorHeap[c.ids];
    RWTexture2D<unorm float4> into = ResourceDescriptorHeap[c.into];
    uint2 seen = ids[id.xy];
    if (seen.x == 0)
    {
        float3 sky = c.look == 0 ? encode(SKY) : c.look == 2 ? float3(128, 128, 128) / 255 : float3(0, 0, 0);
        into[id.xy] = float4(sky, 1);
        return;
    }
    StructuredBuffer<Placed> instances = ResourceDescriptorHeap[c.instances];
    StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[c.vertices];
    StructuredBuffer<uint> indices = ResourceDescriptorHeap[c.indices];
    StructuredBuffer<float4> paints = ResourceDescriptorHeap[c.paints];
    Placed instance = instances[seen.x - 1];
    float4 paint_of = paints[seen.x - 1];
    float3 corner[3];
    for (uint k = 0; k < 3; k++)
        corner[k] = place(instance.rows, vertices[indices[seen.y * 3 + k]].position);
    float3 ray = ray_through(f.view, id.xy, uint2(f.width, f.height));
    float3 normal = normalize(cross(corner[1] - corner[0], corner[2] - corner[0]));
    // Towards the eye, whichever way the triangle is wound.
    if (dot(normal, ray) > 0)
        normal = -normal;
    float light = 0.25 + 0.75 * saturate(dot(normal, normalize(SUN)));

    float3 colour;
    // A drawn line: its own colour, whatever the look.
    if (paint_of.r < 0)
        colour = -1 - paint_of.rgb;
    else if (c.look == 0)
        colour = encode(paint_of.rgb * light);
    else if (c.look == 1)
    {
        Texture2D<float> depths = ResourceDescriptorHeap[c.depth];
        float away = f.near_plane / depths[id.xy];
        // White at 1 m and nearer, black at 1000 m and farther, even steps for each doubling.
        colour = saturate(1 - log2(max(away, 1.0)) / log2(1000.0));
    }
    else if (c.look == 2)
        // None is 128 exactly, on every card.
        colour = (normal * 127 + 128) / 255;
    else if (c.look == 3)
        colour = colour_of(asuint(paint_of.w));
    else
    {
        // Where the ray meets the triangle's plane, and how far that is from each edge.
        float3 across = cross(corner[1] - corner[0], corner[2] - corner[0]);
        float away = dot(corner[0] - f.view.eye.xyz, across) / dot(ray, across);
        float3 at = f.view.eye.xyz + ray * away;
        float nearest = 1e30;
        for (uint k = 0; k < 3; k++)
        {
            float3 edge = corner[(k + 1) % 3] - corner[k];
            nearest = min(nearest, length(cross(at - corner[k], edge)) / length(edge));
        }
        // The width of a pixel at that distance.
        float pixel = abs(away) * 2 * length(f.view.right.xyz) / f.width;
        colour = nearest < pixel ? float3(0.05, 0.05, 0.05) : encode(paint_of.rgb * light);
    }
    into[id.xy] = float4(colour, 1);
}
