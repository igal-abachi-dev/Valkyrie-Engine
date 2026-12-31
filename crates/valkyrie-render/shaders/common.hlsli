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
    float w = dot(d, view.forward.xyz);
    // `right.w` and `up.w` shift the view by less than a pixel, for upscaling; `ray_through`
    // shifts the rays the same way.
    return float4(dot(d, view.right.xyz) / dot(view.right.xyz, view.right.xyz) - view.right.w * w,
                  dot(d, view.up.xyz) / dot(view.up.xyz, view.up.xyz) - view.up.w * w, near_plane, w);
}

// A pixel's `motion` also holds how far the point it looks through moved between the two frames.
// Added to it, this leaves how far the surface itself moved, which is where histories that are
// kept pixel by pixel must look: a still surface then finds its own pixel, and is not blurred.
float2 jitter_moved(Frame f)
{
    float2 before = float2(f.previous.right.w, -f.previous.up.w), now = float2(f.view.right.w, -f.view.up.w);
    return (before - now) * float2(f.width, f.height) * 0.5;
}

// The direction from the eye through a pixel's middle, one long along the view.
float3 ray_through(View view, uint2 pixel, uint2 size)
{
    float2 uv = (float2(pixel) + 0.5) / float2(size) * 2 - 1;
    return view.forward.xyz + (uv.x + view.right.w) * view.right.xyz + (view.up.w - uv.y) * view.up.xyz;
}
