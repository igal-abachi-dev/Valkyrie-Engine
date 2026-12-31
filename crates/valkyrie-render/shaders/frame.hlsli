// Made from the Rust declarations; do not edit.
#ifndef VALKYRIE_FRAME
#define VALKYRIE_FRAME

struct Vertex
{
    float3 position;
    float2 uv;
};

struct Cluster
{
    float3 centre;
    float radius;
    float3 halves;
    uint unused;
    float3 axis;
    float cutoff;
    uint vertex_first;
    uint triangle_first;
    uint vertex_count;
    uint triangle_count;
};

struct Placed
{
    float4 rows[3];
    float4 previous[3];
    uint cluster_first;
    uint cluster_count;
    float largest_scale;
    uint flags;
};

struct View
{
    float4 eye;
    float4 right;
    float4 up;
    float4 forward;
};

struct Frame
{
    View view;
    View previous;
    float4 planes[5];
    uint width;
    uint height;
    float near_plane;
    uint occlusion;
    uint has_history;
    uint pyramid_levels;
    uint pyramid_now;
    uint pyramid_before;
    uint instances;
    uint clusters;
    uint cluster_vertices;
    uint cluster_triangles;
    uint vertices;
    uint counts;
    uint4 pyramid[16];
};

#endif
