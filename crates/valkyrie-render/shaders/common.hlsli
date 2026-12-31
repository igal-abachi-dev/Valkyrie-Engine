// What the passes share: the frame, and placing and projecting a point.

#include "frame.hlsli"

float3 place(float4 rows[3], float3 local)
{
    float4 p = float4(local, 1);
    return float3(dot(rows[0], p), dot(rows[1], p), dot(rows[2], p));
}

// Where a place lands, as a clip position: x and y over w are within -1 and 1 in the view.
float4 project(View view, float3 world, float near_plane)
{
    float3 d = world - view.eye.xyz;
    return float4(dot(d, view.right.xyz) / dot(view.right.xyz, view.right.xyz),
                  dot(d, view.up.xyz) / dot(view.up.xyz, view.up.xyz), near_plane, dot(d, view.forward.xyz));
}

// The direction from the eye through a pixel's middle, one long along the view.
float3 ray_through(View view, uint2 pixel, uint2 size)
{
    float2 uv = (float2(pixel) + 0.5) / float2(size) * 2 - 1;
    return view.forward.xyz + uv.x * view.right.xyz - uv.y * view.up.xyz;
}
