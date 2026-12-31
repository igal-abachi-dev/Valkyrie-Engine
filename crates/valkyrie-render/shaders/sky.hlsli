// Looking up the sky: a picture of it in every direction above the horizon, which `sky.hlsl`
// keeps up to date a part at a time. Alpha is how much of what is behind the clouds gets through.

SamplerState sky_sampler : register(s1); // smooth, held at the edges

float3 dome_direction(float2 uv)
{
    float y = uv.y * uv.y, r = sqrt(max(1 - y * y, 0.0)), a = (uv.x - 0.5) * 6.2831853;
    return float3(cos(a) * r, y, sin(a) * r);
}

float4 sky_at(Texture2D<float4> dome, float3 d)
{
    float2 uv = float2(atan2(d.z, d.x) / 6.2831853 + 0.5, sqrt(saturate(d.y)));
    // The sampler wraps, which is right around and wrong up and down.
    uv.y = clamp(uv.y, 0.5 / 256, 1 - 0.5 / 256);
    return dome.SampleLevel(sky_sampler, uv, 0);
}

// The colour of the air towards the horizon in a direction, which distant things fade into.
float3 haze_at(Texture2D<float4> dome, float3 d)
{
    float3 flat_way = normalize(float3(d.x, 0, d.z) + float3(1e-4, 0, 0));
    return sky_at(dome, normalize(flat_way + float3(0, 0.04, 0))).rgb;
}

// The share of light that gets through the air from the eye to `distance` m along `d`, thinning
// with height.
float clear_air(float fog, float eye_height, float3 d, float distance)
{
    float middle = max(eye_height + d.y * distance * 0.5, 0);
    return exp(-fog * distance * exp(-middle / 300));
}
