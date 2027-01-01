// Turns the visibility buffer into surfaces: for each pixel, what the thing there is made of and
// the way it faces. Which mip of a texture to read is worked out from where the rays of the next
// pixels meet the same triangle, as a compute shader has no screen derivatives.

#include "common.hlsli"
#include "surface.hlsli"

struct Constants
{
    uint frame;
    uint instances;
    uint vertices;
    uint indices;
    uint ids;
    uint materials;
    uint scene;
    uint world; // for what lies under water
    uint colour;
    uint normal;
    uint extra;
    uint glow;
    uint distance;
};
ConstantBuffer<Constants> c : register(b0);
SamplerState repeating : register(s0);

static const uint NONE = 0xffffffff;

// The slope of a few crossing waves; the small ones die away where a pixel is wider than they are.
float3 wave_normal(float2 p, float seconds, float height, float pixel)
{
    // Whole numbers of waves in 4096 m each way, so that nothing jumps where the place wraps.
    // Lengths of 17, 9, 4.7, 2.3 and 1.1 m.
    static const float3 WAVES[5] = { float3(224, 89, 1.0), float3(282, -355, 0.6), float3(-270, 828, 0.35),
                                     float3(1763, -196, 0.22), float3(-3128, -2011, 0.12) };
    float2 slope = 0;
    for (uint k = 0; k < 5; k++)
    {
        float3 w = WAVES[k];
        float2 wave = w.xy * (6.2831853 / 4096);
        float number = length(wave);
        float speed = sqrt(9.81 * number);
        float phase = dot(wave, p) - seconds * speed;
        float fade = saturate(6.2831853 / (number * 4 * pixel) - 0.25);
        slope += wave * cos(phase) * w.z * height * 0.35 * fade;
    }
    return normalize(float3(-slope.x, 1, -slope.y));
}

uint hash(uint v)
{
    v = v * 747796405u + 2891336453u;
    v = ((v >> ((v >> 28) + 4)) ^ v) * 277803737u;
    return (v >> 22) ^ v;
}

// 0 to 1.
float share(uint key)
{
    return float(hash(key) & 0xffffff) / 16777215.0;
}

// The object's own axes and where it is, measured from the eye: textures laid flat against a
// face are measured along these, so they move with the thing and not with the eye.
struct Placing
{
    float3 origin, x, y, z;
};

// Where on its texture a point of a face lies. `side` is the object's axis the face looks along.
float2 uv_of(Placing p, float3 at, float2 mesh_uv, uint side, float tile)
{
    if (tile == 0)
        return mesh_uv;
    float3 d = at - p.origin;
    float3 local = float3(dot(d, p.x), dot(d, p.y), dot(d, p.z)) / tile;
    // On a wall the texture stands upright; on a floor it lies along x and z.
    return side == 1 ? local.xz : side == 0 ? float2(-local.z, -local.y) : float2(local.x, -local.y);
}

// Smooth noise over the ground, 0 to 1, the same wherever the eye stands. The side of its cells
// divides the 4096 m at which places wrap.
float ground_noise(float2 p, float cell, uint salt)
{
    float2 q = p / cell;
    float2 first = floor(q);
    float2 t = q - first;
    t = t * t * (3 - 2 * t);
    int count = int(4096 / cell);
    float v[4];
    for (uint k = 0; k < 4; k++)
    {
        uint2 w = uint2((int2(first) + int2(k & 1, k >> 1)) & (count - 1));
        v[k] = share(w.x + w.y * 8192 + salt * 67108864);
    }
    return lerp(lerp(v[0], v[1], t.x), lerp(v[2], v[3], t.x), t.y);
}

// The slope of the rings that drops make: in each square of half a metre one drop at a time,
// somewhere else each time.
float2 drop_rings(float2 p, float seconds, uint salt)
{
    float2 first = floor(p * 2);
    uint2 w = uint2(int2(first) & 8191);
    uint key = w.x + w.y * 8192 + salt * 67108864;
    float time = seconds * 1.3 + share(key);
    uint drop = uint(floor(time)) * 2654435761u;
    float phase = frac(time);
    float2 centre = (first + 0.35 + 0.3 * float2(share(key ^ drop), share((key ^ drop) + 1))) / 2;
    float2 from = p - centre;
    float out_to = length(from);
    float x = (out_to - phase * 0.15) / 0.022;
    return from / max(out_to, 1e-4) * sin(x * 2.5) * exp(-x * x) * (1 - phase);
}

// Lays the decals that reach a point onto it, in the order given, so that a later one lies on top.
// `spot` is the point as the camera has it, `face` which way its triangle faces and `pixel` how
// wide a pixel is there, in m.
void lay_decals(Scene s, float3 spot, float3 face, float pixel, inout float3 colour, inout float roughness)
{
    if (s.decal_count == 0)
        return;
    int2 cell = int2(floor((spot.xz - s.decal_grid.xy) / s.decal_grid.z));
    int side = int(s.decal_grid.w);
    if (any(cell < 0) || any(cell >= side))
        return;
    StructuredBuffer<uint2> cells = ResourceDescriptorHeap[s.decal_cells];
    StructuredBuffer<uint> list = ResourceDescriptorHeap[s.decal_list];
    StructuredBuffer<DecalRow> decals = ResourceDescriptorHeap[s.decals];
    uint2 range = cells[cell.y * side + cell.x];
    for (uint k = range.x; k < range.x + range.y; k++)
    {
        DecalRow d = decals[list[k]];
        float3 from = spot - d.position;
        float3 p = float3(dot(from, d.across), dot(from, d.rise), dot(from, d.along)); // -1 to 1 inside
        if (any(abs(p) > 1) || dot(face, normalize(d.rise)) < 0.35)
            continue;
        float2 q = p.xz;
        // A pixel, in the units of q.
        float soft = pixel * max(length(d.across), length(d.along));
        float4 paint = float4(d.colour, 1);
        float alpha = 1;
        if (d.map != NONE)
        {
            Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(d.map)];
            float width, height;
            map.GetDimensions(width, height);
            float level = log2(max(soft * 0.5 * max(width, height), 1.0));
            paint *= map.SampleLevel(repeating, clamp(q * 0.5 + 0.5, 0.002, 0.998), level);
        }
        else if (d.shape == 2)
            alpha = saturate((1 - max(abs(q.x), abs(q.y))) / max(soft, 0.01) + 0.5);
        else if (d.shape == 1)
        {
            float angle = atan2(q.y, q.x);
            float seed = (d.seed >> 20) * 0.00614;
            float edge = 0.72 + 0.16 * sin(angle * 5 + seed) + 0.1 * sin(angle * 11 + seed * 2.3);
            alpha = saturate((edge - length(q)) / max(soft, 0.02) + 0.5);
        }
        else
            alpha = saturate((1 - length(q)) / max(soft, 0.3));
        alpha *= d.cover * paint.a;
        colour = lerp(colour, paint.rgb, alpha);
        if (d.roughness >= 0)
            roughness = lerp(roughness, d.roughness, alpha);
    }
}

[numthreads(8, 8, 1)]
void surfaces(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    Frame f = frames[0];
    if (id.x >= f.width || id.y >= f.height)
        return;
    Texture2D<uint2> ids = ResourceDescriptorHeap[c.ids];
    RWTexture2D<unorm float4> out_colour = ResourceDescriptorHeap[c.colour];
    RWTexture2D<uint> out_normal = ResourceDescriptorHeap[c.normal];
    RWTexture2D<unorm float4> out_extra = ResourceDescriptorHeap[c.extra];
    RWTexture2D<float4> out_glow = ResourceDescriptorHeap[c.glow];
    RWTexture2D<float> out_distance = ResourceDescriptorHeap[c.distance];
    uint2 seen = ids[id.xy];
    if (seen.x == 0)
    {
        out_colour[id.xy] = 0;
        out_normal[id.xy] = 0;
        out_extra[id.xy] = 0;
        out_glow[id.xy] = 0;
        out_distance[id.xy] = 0;
        return;
    }
    StructuredBuffer<Placed> instances = ResourceDescriptorHeap[c.instances];
    StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[c.vertices];
    StructuredBuffer<uint> indices = ResourceDescriptorHeap[c.indices];
    StructuredBuffer<MaterialRow> materials = ResourceDescriptorHeap[c.materials];
    Placed instance = instances[seen.x - 1];
    MaterialRow m = materials[instance.material];

    float3 corner[3];
    float2 corner_uv[3];
    for (uint k = 0; k < 3; k++)
    {
        Vertex v = vertices[indices[seen.y * 3 + k]];
        corner[k] = place(instance.rows, v.position);
        corner_uv[k] = v.uv;
    }
    float3 e1 = corner[1] - corner[0], e2 = corner[2] - corner[0];
    float3 across = cross(e1, e2);
    float3 ray = ray_through(f.view, id.xy, uint2(f.width, f.height));
    float3 face = normalize(across);
    // Towards the eye, whichever way the triangle is wound.
    if (dot(face, ray) > 0)
        face = -face;

    Placing p;
    float3 column[3];
    for (uint k = 0; k < 3; k++)
        column[k] = float3(instance.rows[0][k], instance.rows[1][k], instance.rows[2][k]);
    p.x = normalize(column[0]);
    p.y = normalize(column[1]);
    p.z = normalize(column[2]);
    p.origin = float3(instance.rows[0].w, instance.rows[1].w, instance.rows[2].w);
    float3 leaning = abs(float3(dot(face, p.x), dot(face, p.y), dot(face, p.z)));
    uint side = leaning.y >= max(leaning.x, leaning.z) ? 1 : leaning.x >= leaning.z ? 0 : 2;

    // Where this pixel's ray and the next ones' meet the triangle's plane, as shares of its
    // two edges from the first corner.
    float2 uv[3];
    float3 at[3];
    static const uint2 NEXT[3] = { uint2(0, 0), uint2(1, 0), uint2(0, 1) };
    float inverse = 1 / dot(across, across);
    float seen_at = 0; // how far along the view this pixel's surface is
    for (uint k = 0; k < 3; k++)
    {
        float3 r = ray_through(f.view, id.xy + NEXT[k], uint2(f.width, f.height));
        float along = dot(r, across);
        float away = dot(corner[0] - f.view.eye.xyz, across) / (abs(along) < 1e-12 ? 1e-12 : along);
        at[k] = f.view.eye.xyz + r * away;
        if (k == 0)
            seen_at = away;
        float3 from = at[k] - corner[0];
        float u = dot(cross(from, e2), across) * inverse;
        float v = dot(cross(e1, from), across) * inverse;
        float2 mesh_uv = corner_uv[0] + u * (corner_uv[1] - corner_uv[0]) + v * (corner_uv[2] - corner_uv[0]);
        uv[k] = uv_of(p, at[k], mesh_uv, side, m.tile);
    }
    // When upscaling, textures are read as fine as the picture that is shown: `eye.w` is the
    // size the light is worked out at over that size.
    float sharper = f.view.eye.w > 0 ? f.view.eye.w : 1;
    float2 dx = (uv[1] - uv[0]) * sharper, dy = (uv[2] - uv[0]) * sharper;

    float3 colour = m.colour;
    float roughness = m.roughness, metal = m.metal, open_sky = 1;
    float3 normal = face;
    if (m.colour_map != NONE)
    {
        Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(m.colour_map)];
        colour *= map.SampleGrad(repeating, uv[0], dx, dy).rgb;
    }
    if (m.surface_map != NONE)
    {
        Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(m.surface_map)];
        float3 v = map.SampleGrad(repeating, uv[0], dx, dy).rgb;
        open_sky = v.r;
        roughness *= v.g;
        metal *= v.b;
    }
    if (m.normal_map != NONE)
    {
        Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(m.normal_map)];
        float3 n = map.SampleGrad(repeating, uv[0], dx, dy).xyz * 2 - 1;
        // The directions in the world in which the texture's two coordinates grow.
        float3 dpdx = at[1] - at[0], dpdy = at[2] - at[0];
        float det = dx.x * dy.y - dx.y * dy.x;
        if (abs(det) > 1e-20)
        {
            float3 tangent = (dpdx * dy.y - dpdy * dx.y) / det;
            float3 down = (dpdy * dx.x - dpdx * dy.x) / det;
            tangent -= face * dot(face, tangent);
            down -= face * dot(face, down);
            // Coordinates that hardly grow give a direction made of rounding errors.
            if (dot(tangent, tangent) > 1e-12 && dot(down, down) > 1e-12)
                normal = normalize(normalize(tangent) * n.x + normalize(down) * n.y + face * max(n.z, 0.05));
        }
    }

    if (m.waves > 0 && face.y > 0.7)
    {
        StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
        Scene s = scenes[0];
        float2 place_of = at[0].xz + s.eye_world.xz;
        // Seen at a slant, a pixel covers that much more water.
        float away = seen_at * length(ray);
        float slant = max(abs(normalize(at[0] - f.view.eye.xyz).y), 0.03);
        float pixel = away * 2 * length(f.view.right.xyz) / f.width / slant;
        normal = wave_normal(place_of, s.seconds, m.waves, pixel);
        // What is too small to draw as waves still spreads the reflection.
        roughness = clamp(0.02 + pixel * 0.02, 0.02, 0.2);
    }

    // Water shows foam where something lies close below it, breaking up and closing again.
    float foam = 0;
    if (m.waves > 0 && face.y > 0.7)
    {
        StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
        Scene s = scenes[0];
        RaytracingAccelerationStructure world = ResourceDescriptorHeap[c.world];
        RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES | RAY_FLAG_FORCE_OPAQUE> query;
        RayDesc down;
        down.Origin = at[0] - float3(0, 0.005, 0);
        down.Direction = float3(0, -1, 0);
        down.TMin = 0;
        down.TMax = 0.6;
        query.TraceRayInline(world, RAY_FLAG_NONE, 1, down);
        query.Proceed();
        if (query.CommittedStatus() != COMMITTED_NOTHING)
        {
            float shallow = 1 - query.CommittedRayT() / 0.6;
            float2 where = at[0].xz + s.eye_world.xz;
            float broken = 0.5 + 0.5 * sin(where.x * 5.3 + s.seconds * 1.7 + sin(where.y * 3.1))
                                     * sin(where.y * 4.7 - s.seconds * 1.3 + sin(where.x * 2.3));
            foam = saturate(shallow * 1.6 - broken * 0.7);
        }
        colour = lerp(colour, 0.75, foam);
        roughness = lerp(roughness, 0.9, foam);
    }

    // Pictures laid onto surfaces; water, and what gives its own colour, take none.
    if (!m.unlit && m.waves == 0)
    {
        StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
        float pixel = seen_at * length(ray) * 2 * length(f.view.right.xyz) / f.width;
        lay_decals(scenes[0], at[0], face, pixel, colour, roughness);
    }

    float3 glow = m.glow;
    if (m.vary > 0)
    {
        uint key = instance.variation;
        colour *= 1 + m.vary * (share(key) * 2 - 1);
        float warm = share(key + 2) * 2 - 1;
        glow *= (1 + m.vary * (share(key + 1) * 2 - 1)) * (1 + m.vary * warm * float3(0.25, 0, -0.25));
    }

    // Wet: what the material says, and what the weather does to whatever has no roof over it.
    StructuredBuffer<Scene> weather = ResourceDescriptorHeap[c.scene];
    Scene sky = weather[0];
    float wet = m.wet, puddle = 0;
    if ((sky.wetness > 0 || sky.puddles > 0) && m.waves == 0 && m.unlit == 0)
    {
        RaytracingAccelerationStructure world = ResourceDescriptorHeap[c.world];
        RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES | RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> query;
        RayDesc up;
        up.Origin = at[0] + face * 0.02;
        up.Direction = float3(0, 1, 0);
        up.TMin = 0;
        up.TMax = 60;
        query.TraceRayInline(world, RAY_FLAG_NONE, 1, up);
        query.Proceed();
        if (query.CommittedStatus() == COMMITTED_NOTHING)
        {
            wet = max(wet, sky.wetness);
            if (sky.puddles > 0 && face.y > 0.98)
            {
                float2 where = at[0].xz + sky.eye_world.xz;
                float low = ground_noise(where, 4, 1) * 0.65 + ground_noise(where, 1, 2) * 0.35;
                float cut = 1.05 - sky.puddles * 1.15;
                puddle = smoothstep(cut - 0.04, cut + 0.04, low);
            }
        }
    }
    wet = max(wet, puddle);
    if (wet > 0 && m.waves == 0)
    {
        // Water fills the pores, so that less light comes back, and lies smooth on what is level;
        // down a wall it runs off.
        float level = smoothstep(0.3, 0.9, face.y);
        colour *= 1 - 0.45 * wet * (1 - metal);
        roughness = lerp(roughness, min(roughness, 0.06), wet * (0.5 + 0.5 * level));
    }
    if (puddle > 0)
    {
        colour *= 1 - 0.3 * puddle;
        roughness = lerp(roughness, 0.02, puddle);
        normal = normalize(lerp(normal, face, puddle));
        if (sky.rain > 0)
        {
            float2 where = at[0].xz + sky.eye_world.xz;
            // Gone where a pixel is wider than a ring.
            float pixel = seen_at * length(ray) * 2 * length(f.view.right.xyz) / f.width;
            float2 slope = drop_rings(where, sky.seconds, 3) + drop_rings(where + 0.27, sky.seconds, 4);
            slope *= 0.35 * sky.rain * puddle * (1 - smoothstep(0.025, 0.07, pixel));
            normal = normalize(normal + float3(-slope.x, 0, -slope.y));
        }
    }

    out_colour[id.xy] = float4(sqrt(saturate(colour)), saturate(roughness));
    out_normal[id.xy] = pack_normal(normal);
    // The last says water, or, where the surface is unlit, a line or a word drawn over the things.
    bool drawn_over = false;
    if (m.unlit)
    {
        StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
        drawn_over = seen.x - 1 >= scenes[0].overlay_from;
    }
    out_extra[id.xy] = float4(saturate(metal), saturate(open_sky), m.unlit,
                              m.unlit ? drawn_over : m.waves > 0 && foam < 0.5);
    out_glow[id.xy] = float4(glow, 0);
    out_distance[id.xy] = seen_at;
}
