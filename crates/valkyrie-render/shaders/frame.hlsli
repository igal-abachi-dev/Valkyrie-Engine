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
    uint material;
    uint variation;
    uint cut;
    float cut_tile;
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
    uint indices;
    uint4 pyramid[16];
};

struct MaterialRow
{
    float3 colour;
    float roughness;
    float3 glow;
    float metal;
    uint colour_map;
    uint normal_map;
    uint surface_map;
    float tile;
    float vary;
    uint unlit;
    float waves;
    float wet;
    float opacity;
    uint feather;
};

struct Scene
{
    float4 sun_towards;
    float4 sun_colour;
    float4 grid;
    uint frame_index;
    uint has_history;
    float seconds;
    float night;
    float clouds;
    float fog;
    float4 eye_world;
    uint dome;
    uint lamps;
    uint cells;
    uint cell_lamps;
    uint air;
    uint volumes;
    uint volume_count;
    float4 lift;
    float4 gamma;
    float4 gain;
    float4 tint;
    float contrast;
    uint graded;
    float wetness;
    float puddles;
    float rain;
    uint emitters;
    uint emitter_count;
    uint4 holes;
    float4 decal_grid;
    uint decals;
    uint decal_cells;
    uint decal_list;
    uint decal_count;
    float bands;
    float outline;
    uint overlay_from;
};

struct LampRow
{
    float3 position;
    float size;
    float3 colour;
    float reach;
    float3 aim;
    float bias;
};

struct DecalRow
{
    float3 position;
    float cover;
    float3 across;
    uint shape;
    float3 rise;
    uint map;
    float3 along;
    uint seed;
    float3 colour;
    float roughness;
};

struct EmitterRow
{
    float3 middle;
    uint number;
    float3 side_x;
    float red;
    float3 side_y;
    float green;
    float3 side_z;
    float blue;
};

struct FogRow
{
    float4 centre;
    float4 across;
    float4 up;
    float4 along;
    float4 colour;
    float4 shape;
};

#endif
