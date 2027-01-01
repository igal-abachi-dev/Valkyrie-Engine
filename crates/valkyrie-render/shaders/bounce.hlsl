// Light that has bounced once: a ray from every second pixel each way, gathered over frames and
// smoothed. And mirrors: a ray from every pixel that shines enough, gathered over frames.

#include "trace.hlsli"

struct Constants
{
    uint frame;
    uint scene;
    uint distance;
    uint normal;
    uint colour;
    uint extra;
    uint motion;
    uint old_distance;
    uint old_normal;
    // rays
    uint world;
    uint placed;
    uint vertices;
    uint indices;
    uint first;
    uint materials;
    uint dome;
    // what is gathered
    uint noisy;   // this frame's rays
    uint before;  // what was gathered until the last frame
    uint gathered;
    uint step_width; // of the smoothing
};
ConstantBuffer<Constants> c : register(b0);

Frame frame_of()
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    return frames[0];
}

Scene scene_of()
{
    StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
    holes = scenes[0].holes;
    return scenes[0];
}

Hits hits_of()
{
    Hits h;
    h.world = c.world;
    h.placed = c.placed;
    h.vertices = c.vertices;
    h.indices = c.indices;
    h.first = c.first;
    h.materials = c.materials;
    h.dome = c.dome;
    return h;
}

uint2 pixel_of(Frame f, Scene s, uint2 half_at)
{
    return full_pixel(uint2(f.width, f.height), s.frame_index, half_at);
}

uint2 half_size(Frame f)
{
    return (uint2(f.width, f.height) + 1) / 2;
}

[numthreads(8, 8, 1)]
void bounce(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (any(id.xy >= half_size(f)))
        return;
    Scene s = scene_of();
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
    Texture2D<float4> extras = ResourceDescriptorHeap[c.extra];
    RWTexture2D<float4> noisy = ResourceDescriptorHeap[c.noisy];
    uint2 at = pixel_of(f, s, id.xy);
    float distance = distances[at];
    if (distance <= 0 || extras[at].b > 0.5)
    {
        noisy[id.xy] = 0;
        return;
    }
    float3 way = ray_through(f.view, at, uint2(f.width, f.height));
    float3 position = f.view.eye.xyz + way * distance;
    float3 normal = unpack_normal(normals[at]);
    uint rng = seed_for(id.xy, s.frame_index, 3);
    // More rays where the surface's plane allows: towards the normal, by the cosine.
    float2 xi = spread(id.xy, s.frame_index, 3);
    float a = xi.x * 2 * PI, u = xi.y;
    float3 t = normalize(cross(abs(normal.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), normal));
    float3 b = cross(normal, t);
    float3 direction = t * (cos(a) * sqrt(u)) + b * (sin(a) * sqrt(u)) + normal * sqrt(1 - u);
    float away;
    float3 from = lifted(position, normal, distance);
    float3 glowing;
    uint emitter;
    float3 light = along(s, hits_of(), from, direction, 250, rng, away, glowing, emitter);
    float3 aimed = 0;
    if (emitter != NOT_AIMED)
    {
        // Its glow is mostly the aimed ray's to bring.
        StructuredBuffer<EmitterRow> emitters = ResourceDescriptorHeap[s.emitters];
        float cosine = max(dot(normal, direction), 0.0) / PI;
        aimed = glowing * (1 - aimed_share(aimed_at(emitters[emitter], from, direction), cosine));
    }
    else
        light += glowing;
    // A rare very bright hit would sparkle for many frames.
    light *= min(1, 8 / max(luminance(light), 1e-4));
    float3 pick = float3(rnd(rng), spread(id.xy, s.frame_index, 7));
    aimed += glow_aimed(s, hits_of(), from, normal, pick, rng);
    noisy[id.xy] = float4(light + aimed, 0);
}

// Where this surface was last frame, and whether what was there then is the same one.
bool was_there(Frame f, float3 position, float3 normal, int2 at, Texture2D<float> distances, Texture2D<uint> normals)
{
    if (any(at < 0) || at.x >= int(f.width) || at.y >= int(f.height))
        return false;
    float old = distances[at];
    float expected = dot(position - f.previous.eye.xyz, f.previous.forward.xyz);
    return old > 0 && abs(old - expected) < 0.03 * expected + 0.15 && dot(normal, unpack_normal(normals[at])) > 0.7;
}

// Adds this frame's ray to what was gathered. `scale` is full pixels per gathered one.
void gather(uint2 id, uint2 pixel, int scale, float most)
{
    Frame f = frame_of();
    Scene s = scene_of();
    Texture2D<float4> noisy = ResourceDescriptorHeap[c.noisy];
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    RWTexture2D<float4> gathered = ResourceDescriptorHeap[c.gathered];
    float3 now = noisy[id].rgb;
    float count = 1;
    float distance = distances[pixel];
    if (distance > 0 && s.has_history != 0)
    {
        Texture2D<float2> motion = ResourceDescriptorHeap[c.motion];
        Texture2D<float> old_distances = ResourceDescriptorHeap[c.old_distance];
        Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
        Texture2D<uint> old_normals = ResourceDescriptorHeap[c.old_normal];
        Texture2D<float4> before = ResourceDescriptorHeap[c.before];
        float3 position = f.view.eye.xyz + ray_through(f.view, pixel, uint2(f.width, f.height)) * distance;
        float3 normal = unpack_normal(normals[pixel]);
        float2 at = float2(id) + (motion[pixel] + jitter_moved(f)) / scale;
        int2 base = int2(floor(at));
        float2 t = at - base;
        int2 size = scale == 1 ? int2(f.width, f.height) : int2(half_size(f));
        float3 sum = 0;
        float weight = 0, counts = 0;
        for (uint k = 0; k < 4; k++)
        {
            int2 q = base + int2(k & 1, k >> 1);
            float w = ((k & 1) != 0 ? t.x : 1 - t.x) * ((k >> 1) != 0 ? t.y : 1 - t.y);
            if (w <= 0 || any(q < 0) || any(q >= size))
                continue;
            // The pixel that the last frame looked through for that place.
            int2 then = scale == 1 ? q : int2(full_pixel(uint2(f.width, f.height), s.frame_index - 1, uint2(q)));
            if (!was_there(f, position, normal, then, old_distances, old_normals))
                continue;
            float4 old = before[q];
            sum += old.rgb * w;
            counts += old.a * w;
            weight += w;
        }
        if (weight > 0.01)
        {
            count = min(counts / weight + 1, most);
            now = lerp(sum / weight, now, 1 / count);
        }
    }
    gathered[id] = float4(now, count);
}

[numthreads(8, 8, 1)]
void bounce_temporal(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (any(id.xy >= half_size(f)))
        return;
    gather(id.xy, pixel_of(f, scene_of(), id.xy), 2, 32);
}

// A wider blur each time it runs, among neighbours on the same surface.
[numthreads(8, 8, 1)]
void bounce_blur(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (any(id.xy >= half_size(f)))
        return;
    Scene s = scene_of();
    Texture2D<float4> source = ResourceDescriptorHeap[c.before];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.gathered];
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
    float4 centre = source[id.xy];
    uint2 pixel = pixel_of(f, s, id.xy);
    float distance = distances[pixel];
    if (distance <= 0)
    {
        into[id.xy] = centre;
        return;
    }
    float3 position = f.view.eye.xyz + ray_through(f.view, pixel, uint2(f.width, f.height)) * distance;
    float3 normal = unpack_normal(normals[pixel]);
    static const float KERNEL[2] = { 0.5, 0.25 };
    int2 size = int2(half_size(f));
    float3 sum = 0;
    float weight = 0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 q = int2(id.xy) + int2(x, y) * int(c.step_width);
            if (any(q < 0) || any(q >= size))
                continue;
            uint2 other_pixel = pixel_of(f, s, q);
            float other = distances[other_pixel];
            if (other <= 0)
                continue;
            float3 at = f.view.eye.xyz + ray_through(f.view, other_pixel, uint2(f.width, f.height)) * other;
            float w = KERNEL[abs(x)] * KERNEL[abs(y)]
                      * pow(saturate(dot(normal, unpack_normal(normals[other_pixel]))), 32)
                      * exp(-abs(dot(at - position, normal)) / (0.01 * distance + 0.02));
            sum += source[q].rgb * w;
            weight += w;
        }
    into[id.xy] = float4(weight > 0 ? sum / weight : centre.rgb, centre.a);
}

[numthreads(8, 8, 1)]
void mirror(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (id.x >= f.width || id.y >= f.height)
        return;
    Scene s = scene_of();
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    RWTexture2D<float4> noisy = ResourceDescriptorHeap[c.noisy];
    float distance = distances[id.xy];
    Texture2D<float4> extras = ResourceDescriptorHeap[c.extra];
    float4 extra = extras[id.xy];
    noisy[id.xy] = 0;
    if (distance <= 0 || extra.b > 0.5)
        return;
    Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
    Texture2D<float4> colours = ResourceDescriptorHeap[c.colour];
    float4 colour = colours[id.xy];
    float3 way = ray_through(f.view, id.xy, uint2(f.width, f.height));
    float3 v = -normalize(way);
    float3 normal = unpack_normal(normals[id.xy]);
    float rough = colour.a;
    float3 strength = mirror_strength(normal, v, rough, colour.rgb * colour.rgb, extra.r, extra.a > 0.5);
    if (max(strength.x, max(strength.y, strength.z)) <= 0.02)
        return;
    float3 position = f.view.eye.xyz + way * distance;
    uint rng = seed_for(id.xy, s.frame_index, 5);
    // A mirror turns the ray about its normal; a rougher surface about one of many near it.
    float3 half_way = normal;
    if (rough > 0.06)
    {
        float2 xi = spread(id.xy, s.frame_index, 4);
        float a2 = pow(rough, 4);
        float cos_t = sqrt((1 - xi.y) / (1 + (a2 - 1) * xi.y)), sin_t = sqrt(max(1 - cos_t * cos_t, 0.0));
        float3 side = normalize(cross(abs(normal.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), normal));
        half_way = normalize((side * cos(xi.x * 2 * PI) + cross(normal, side) * sin(xi.x * 2 * PI)) * sin_t + normal * cos_t);
    }
    float3 direction = reflect(-v, half_way);
    if (dot(direction, normal) < 0.02)
        direction = reflect(-v, normal);
    float away;
    float3 glowing;
    uint emitter;
    float3 light = along(s, hits_of(), lifted(position, normal, distance), direction, 1000, rng, away, glowing, emitter);
    light += glowing;
    light *= min(1, 16 / max(luminance(light), 1e-4));
    // Far things fade into the air in a mirror too.
    Texture2D<float4> dome = ResourceDescriptorHeap[c.dome];
    if (away < 1000)
        light = lerp(haze_at(dome, direction), light, clear_air(s.fog, s.eye_world.y, direction, away));
    noisy[id.xy] = float4(light, 1);
}

[numthreads(8, 8, 1)]
void mirror_temporal(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (id.x >= f.width || id.y >= f.height)
        return;
    gather(id.xy, id.xy, 1, 16);
}

// The same light by the slow way, for checking the fast one against: every pixel, every lamp
// asked whether it can be seen, nothing smoothed, added up over as many frames as it is run.
// `gathered` is the sum so far, `before` the glow of each surface and `step_width` the number of
// this frame.
[numthreads(8, 8, 1)]
void reference(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (id.x >= f.width || id.y >= f.height)
        return;
    Scene s = scene_of();
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    Texture2D<float4> extras = ResourceDescriptorHeap[c.extra];
    Texture2D<float4> colours = ResourceDescriptorHeap[c.colour];
    Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
    RWStructuredBuffer<float4> sum = ResourceDescriptorHeap[c.gathered];
    uint place = id.y * f.width + id.x;
    float3 lit = 0;
    float distance = distances[id.xy];
    float4 extra = extras[id.xy];
    if (distance > 0 && extra.b <= 0.5)
    {
        RaytracingAccelerationStructure world = ResourceDescriptorHeap[c.world];
        float4 colour = colours[id.xy];
        float3 albedo = colour.rgb * colour.rgb;
        float3 way = ray_through(f.view, id.xy, uint2(f.width, f.height));
        Point p;
        p.position = f.view.eye.xyz + way * distance;
        p.normal = unpack_normal(normals[id.xy]);
        p.view = -normalize(way);
        p.diffuse = albedo * (1 - extra.r);
        p.f0 = lerp(0.04, albedo, extra.r);
        p.rough = colour.a;
        float3 from = lifted(p.position, p.normal, distance);
        uint rng = seed_for(id.xy, s.frame_index, 9);
        float2 xi = float2(rnd(rng), rnd(rng));
        float3 toward = normalize(s.sun_towards.xyz);
        float3 sun = reflected(p, toward, s.sun_colour.rgb);
        if (any(sun > 0) && sees(world, from, in_cone(toward, s.sun_towards.w, xi), 2000, MASK_ALL))
            lit += sun;
        StructuredBuffer<uint2> cells = ResourceDescriptorHeap[s.cells];
        StructuredBuffer<uint> listed = ResourceDescriptorHeap[s.cell_lamps];
        StructuredBuffer<LampRow> lamps = ResourceDescriptorHeap[s.lamps];
        uint2 cell = cell_of(s, cells, p.position);
        for (uint k = 0; k < cell.y; k++)
        {
            LampRow lamp = lamps[listed[cell.x + k]];
            float3 to;
            float3 light = lamp_light(lamp, p.position, to);
            float3 back = reflected(p, to, light);
            if (all(back <= 0))
                continue;
            float z = rnd(rng) * 2 - 1, r = sqrt(max(1 - z * z, 0.0)), angle = rnd(rng) * 2 * PI;
            float3 aim = lamp.position + float3(cos(angle) * r, z, sin(angle) * r) * lamp.size - from;
            float far = length(aim);
            if (sees(world, from, aim / far, far - 0.02, MASK_LAMP))
                lit += back;
        }
        float a = rnd(rng) * 2 * PI, u = rnd(rng);
        float3 t = normalize(cross(abs(p.normal.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), p.normal));
        float3 b = cross(p.normal, t);
        float3 direction = t * (cos(a) * sqrt(u)) + b * (sin(a) * sqrt(u)) + p.normal * sqrt(1 - u);
        float away;
        // By chance alone, with no ray aimed: what the fast way is checked against.
        float3 glowing;
        uint emitter;
        float3 soft = along(s, hits_of(), from, direction, 250, rng, away, glowing, emitter);
        soft *= min(1, 8 / max(luminance(soft), 1e-4));
        soft += glowing;
        soft *= extra.g;
        lit += p.diffuse * soft + albedo * extra.r * soft * saturate(p.rough * 1.8);
        float3 strength = mirror_strength(p.normal, p.view, p.rough, albedo, extra.r, extra.a > 0.5);
        if (max(strength.x, max(strength.y, strength.z)) > 0.02)
        {
            float3 half_way = p.normal;
            if (p.rough > 0.06)
            {
                float a2 = pow(p.rough, 4), v = rnd(rng), turn = rnd(rng) * 2 * PI;
                float cos_t = sqrt((1 - v) / (1 + (a2 - 1) * v)), sin_t = sqrt(max(1 - cos_t * cos_t, 0.0));
                float3 side = normalize(cross(abs(p.normal.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), p.normal));
                half_way = normalize((side * cos(turn) + cross(p.normal, side) * sin(turn)) * sin_t + p.normal * cos_t);
            }
            float3 seen = reflect(-p.view, half_way);
            if (dot(seen, p.normal) < 0.02)
                seen = reflect(-p.view, p.normal);
            float3 light = along(s, hits_of(), from, seen, 1000, rng, away, glowing, emitter);
            light += glowing;
            light *= min(1, 16 / max(luminance(light), 1e-4));
            Texture2D<float4> dome = ResourceDescriptorHeap[c.dome];
            if (away < 1000)
                light = lerp(haze_at(dome, seen), light, clear_air(s.fog, s.eye_world.y, seen, away));
            lit += light * strength;
        }
        Texture2D<float4> glows = ResourceDescriptorHeap[c.before];
        lit += glows[id.xy].rgb;
    }
    sum[place] = (c.step_width == 0 ? 0 : sum[place]) + float4(lit, 1);
}
