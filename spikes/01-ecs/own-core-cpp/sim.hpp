// The same workload as common/src/lib.rs, operation for operation.
#pragma once
#include <algorithm>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <vector>

constexpr size_t TARGET = 100'000;
constexpr float DT = 1.0f / 60.0f;
constexpr float WORLD = 200.0f;
constexpr float CELL = 2.0f;
constexpr int GRID = int(WORLD / CELL) * 2;

inline uint64_t mix(uint64_t x) {
    x += 0x9E3779B97F4A7C15ull;
    x = (x ^ (x >> 30)) * 0xBF58476D1CE4E5B9ull;
    x = (x ^ (x >> 27)) * 0x94D049BB133111EBull;
    return x ^ (x >> 31);
}
inline float unit(uint64_t x) { return float(x & 0xFFFF) / 32768.0f - 1.0f; }

struct Vec3 { float v[3]; };
struct Spawn { Vec3 pos, vel; float health; uint32_t life; };

inline Spawn spawn_values(uint64_t id) {
    uint64_t a = mix(id), b = mix(a);
    return {{{unit(a) * WORLD * 0.5f, unit(a >> 16) * 4.0f, unit(a >> 32) * WORLD * 0.5f}},
            {{unit(b) * 4.0f, 0.0f, unit(b >> 16) * 4.0f}},
            40.0f + float((b >> 32) & 63),
            10u + uint32_t((b >> 40) & 127)};
}

inline void steer(uint64_t id, uint64_t tick, const Vec3& pos, Vec3& vel) {
    uint64_t r = mix(id ^ (tick * 0xD1B54A32D192ED03ull));
    vel.v[0] += unit(r) * 0.2f - pos.v[0] * 0.001f;
    vel.v[2] += unit(r >> 16) * 0.2f - pos.v[2] * 0.001f;
    float s = std::sqrt(vel.v[0] * vel.v[0] + vel.v[2] * vel.v[2]);
    if (s > 8.0f) {
        vel.v[0] *= 8.0f / s;
        vel.v[2] *= 8.0f / s;
    }
}

inline void integrate(Vec3& pos, Vec3& vel) {
    for (int k = 0; k < 3; ++k) pos.v[k] += vel.v[k] * DT;
    for (int k : {0, 2}) {
        if (std::fabs(pos.v[k]) > WORLD * 0.5f) {
            vel.v[k] = -vel.v[k];
            pos.v[k] = std::clamp(pos.v[k], -WORLD * 0.5f, WORLD * 0.5f);
        }
    }
}

inline bool toggles_burning(uint64_t id, uint64_t tick) { return mix((id * 31) ^ tick) % 100 == 0; }

struct Grid {
    std::vector<uint32_t> start, cells, next;
    std::vector<Vec3> items;

    static void cell_of(const Vec3& p, int& x, int& z) {
        auto f = [](float v) { return std::clamp(int((v + WORLD) / CELL), 0, GRID - 1); };
        x = f(p.v[0]);
        z = f(p.v[2]);
    }

    void build(const std::vector<Vec3>& points) {
        start.assign(GRID * GRID + 1, 0);
        cells.clear();
        for (const Vec3& p : points) {
            int x, z;
            cell_of(p, x, z);
            uint32_t c = uint32_t(z * GRID + x);
            cells.push_back(c);
            start[c + 1]++;
        }
        for (size_t i = 1; i < start.size(); ++i) start[i] += start[i - 1];
        items.resize(points.size());
        next = start;
        for (size_t i = 0; i < points.size(); ++i) items[next[cells[i]]++] = points[i];
    }

    void separate(const Vec3& pos, Vec3& vel) const {
        int cx, cz, found = 0;
        cell_of(pos, cx, cz);
        for (int z = std::max(cz - 1, 0); z <= std::min(cz + 1, GRID - 1); ++z) {
            for (int x = std::max(cx - 1, 0); x <= std::min(cx + 1, GRID - 1); ++x) {
                int c = z * GRID + x;
                for (uint32_t i = start[c]; i < start[c + 1]; ++i) {
                    float dx = pos.v[0] - items[i].v[0], dz = pos.v[2] - items[i].v[2];
                    float d2 = dx * dx + dz * dz;
                    if (d2 > 0.0f && d2 < 1.0f) {
                        float w = (1.0f - d2) * 0.5f;
                        vel.v[0] += dx * w;
                        vel.v[2] += dz * w;
                        if (++found == 8) return;
                    }
                }
            }
        }
    }
};

inline uint64_t entity_hash(uint64_t id, const Vec3& pos, const Vec3& vel, float health, uint32_t life, bool burning) {
    uint64_t h = mix(id);
    for (float f : {pos.v[0], pos.v[1], pos.v[2], vel.v[0], vel.v[1], vel.v[2], health})
        h = mix(h ^ std::bit_cast<uint32_t>(f));
    return mix(h ^ life ^ (uint64_t(burning) << 32));
}
