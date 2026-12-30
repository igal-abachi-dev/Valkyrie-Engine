// A car drives into a lived-in building, on Jolt and on PhysX.
// "welded" keeps every body free from the start; "held" releases the part the car reaches,
// as a game would. Usage: building <jolt|physx> <welded|held> <threads> [truck]
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#include "building.h"

// The PhysX wrapper's other calls have the same shape as Jolt's; shim.h does not list them.
extern "C" {
void* physx_create(const BodyDesc*, int, const Params*, int);
void physx_step(void*, float);
void physx_state(void*, float*);
void physx_set_velocity(void*, int, float, float, float);
void physx_weld(void*, int, int);
int physx_break_welds(void*, float);
int physx_errors(void*);
}

struct Api {
    void* (*create)(const BodyDesc*, int, const Params*, int);
    void (*step)(void*, float);
    void (*state)(void*, float*);
    void (*set_velocity)(void*, int, float, float, float);
    void (*weld)(void*, int, int);
    int (*break_welds)(void*, float);
    void (*link)(void*, int, int, float, float, float);
    void (*release)(void*, int);
    int (*awake)(void*);
    int (*errors)(void*);
};
static int jolt_break(void* w, float force) { return jolt_break_welds(w, force, 1.0f / 60.0f); }

constexpr float BREAK_FORCE = 200000.0f;  // N
constexpr int REST = 600, AFTER = 600;    // ticks of 1/60 s

struct Vec {
    float x, y, z;
};
static Vec rotate(const float* q, Vec v) {
    const float x = q[0], y = q[1], z = q[2], w = q[3];
    const float tx = 2 * (y * v.z - z * v.y), ty = 2 * (z * v.x - x * v.z), tz = 2 * (x * v.y - y * v.x);
    return {v.x + w * tx + y * tz - z * ty, v.y + w * ty + z * tx - x * tz, v.z + w * tz + x * ty - y * tx};
}
static double percentile(std::vector<double> v, double p) {
    std::sort(v.begin(), v.end());
    return v[size_t(p * double(v.size() - 1))];
}

int main(int argc, char** argv) {
    if (argc < 4) return 1;
    const std::string engine = argv[1], mode = argv[2];
    const int threads = std::atoi(argv[3]);
    const bool physx = engine == "physx", held = mode == "held", truck = argc > 4;
    // The settings chosen in spike 2.
    for (const char* kv : {"JOLT_STEPS=2", "JOLT_VEL=8", "JOLT_POS=1", "JOLT_CAST=fast", "PHYSX_SOLVER=tgs", "PHYSX_POS=8", "PHYSX_CCD=fast", "PHYSX_MAXDEPEN=5"})
        if (!std::getenv(std::string(kv, std::strchr(kv, '=')).c_str())) _putenv(kv);  // the environment wins
    const Api api = physx ? Api{physx_create, physx_step, physx_state, physx_set_velocity, physx_weld, physx_break_welds,
                                physx_link, physx_release, physx_awake, physx_errors}
                          : Api{jolt_create, jolt_step, jolt_state, jolt_set_velocity, jolt_weld, jolt_break,
                                jolt_link, jolt_release, jolt_awake, jolt_errors};

    const Building b = make_building(held, truck);
    const int n = int(b.bodies.size());
    const Params params{{0, -9.81f, 0}, 0.6f, 0.05f, 1};
    void* world = api.create(b.bodies.data(), n, &params, threads);
    for (auto [first, second] : b.welds) api.weld(world, first, second);
    for (const Link& l : b.links) api.link(world, l.a, l.b, l.at[0], l.at[1], l.at[2]);

    std::vector<float> start(size_t(n) * 13), now(size_t(n) * 13);
    api.state(world, start.data());
    std::vector<Vec> local_a, local_b;
    for (const Link& l : b.links) {
        local_a.push_back({l.at[0] - b.bodies[l.a].pos[0], l.at[1] - b.bodies[l.a].pos[1], l.at[2] - b.bodies[l.a].pos[2]});
        local_b.push_back({l.at[0] - b.bodies[l.b].pos[0], l.at[1] - b.bodies[l.b].pos[1], l.at[2] - b.bodies[l.b].pos[2]});
    }
    auto stretch = [&] {  // how far the two sides of the worst ball joint have come apart
        float worst = 0;
        for (size_t i = 0; i < b.links.size(); ++i) {
            const float* sa = &now[size_t(b.links[i].a) * 13];
            const float* sb = &now[size_t(b.links[i].b) * 13];
            const Vec a = rotate(sa + 3, local_a[i]), c = rotate(sb + 3, local_b[i]);
            worst = std::max(worst, std::hypot(sa[0] + a.x - sb[0] - c.x, sa[1] + a.y - sb[1] - c.y, sa[2] + a.z - sb[2] - c.z));
        }
        return worst;
    };
    auto moved = [&](int i) {
        const float* a = &start[size_t(i) * 13];
        const float* c = &now[size_t(i) * 13];
        return std::hypot(c[0] - a[0], c[1] - a[1], c[2] - a[2]);
    };

    std::vector<double> ms;
    int broken = 0;
    auto step = [&] {
        const auto begin = std::chrono::steady_clock::now();
        api.step(world, 1.0f / 60.0f);
        broken += api.break_welds(world, BREAK_FORCE);
        ms.push_back(std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - begin).count());
    };

    std::printf("vehicle=%s ", truck ? "truck" : "car");
    std::printf("engine=%s mode=%s threads=%d sleep=%d bodies=%d welds=%zu joints=%zu people=%d\n", engine.c_str(), mode.c_str(), threads,
                std::getenv("PHYSICS_SLEEP") ? 1 : 0, n, b.welds.size(), b.links.size(), b.people);
    for (int t = 0; t < REST; ++t) step();
    api.state(world, now.data());
    float structure = 0;
    int furniture = 0, fallen = 0;
    for (int i = 0; i < n; ++i) {
        if (is_structure(b.parts[i])) structure = std::max(structure, moved(i));
        if (is_furniture(b.parts[i])) furniture += moved(i) > 0.05f;
        if (b.parts[i] == Part::Head) fallen += start[size_t(i) * 13 + 1] - now[size_t(i) * 13 + 1] > 0.5f;
    }
    std::printf("  rest:  welds_broken=%d structure_moved_cm=%.1f furniture_moved=%d people_fallen=%d/%d awake=%d step_ms_p50=%.2f p99=%.2f\n", broken,
                structure * 100, furniture, fallen, b.people, api.awake(world), percentile(ms, 0.5), percentile(ms, 0.99));

    ms.clear();
    const int before = broken;
    bool released = false;
    float fastest = 0, worst_stretch = 0;
    api.set_velocity(world, b.car, 0, 0, -16.7f);  // 60 km/h
    for (int t = 0; t < AFTER; ++t) {
        step();
        api.state(world, now.data());
        if (!released && now[size_t(b.car) * 13 + 2] - b.bodies[b.car].half[2] < 6.6f) {
            for (int i = 0; i < n; ++i)
                if (b.bodies[i].motion == 1 && std::hypot(b.bodies[i].pos[0] + 2.0f, b.bodies[i].pos[2] - 6.0f) < 6.0f) api.release(world, i);
            released = true;
        }
        for (int i = 0; i < n; ++i)
            fastest = std::max(fastest, std::hypot(now[size_t(i) * 13 + 7], now[size_t(i) * 13 + 8], now[size_t(i) * 13 + 9]));
        worst_stretch = std::max(worst_stretch, stretch());
        if (std::getenv("VALK_TRACE") && t < 90 && t % 3 == 0) {
            const float* c = &now[size_t(b.car) * 13];
            std::printf("    t=%d car x=%.2f y=%.2f z=%.2f vy=%.2f vz=%.2f broken=%d\n", t, c[0], c[1], c[2], c[8], c[9], broken - before);
        }
    }
    int displaced = 0, shifted = 0, scattered = 0, hit = 0, under = 0, lost = 0;
    float residual = 0;
    uint64_t hash = 0xCBF29CE484222325ull;
    for (int i = 0; i < n; ++i) {
        const float* s = &now[size_t(i) * 13];
        if (is_structure(b.parts[i])) displaced += moved(i) > 0.5f;
        if (is_structure(b.parts[i])) shifted += moved(i) > 0.05f;
        if (is_furniture(b.parts[i])) scattered += moved(i) > 0.3f;
        if (b.parts[i] == Part::Torso) hit += moved(i) > 0.3f;
        if (i) under += s[1] < -0.3f;
        if (i) lost += std::hypot(s[0], s[2]) > 70.0f;
        residual = std::max(residual, std::hypot(s[7], s[8], s[9]));
        for (int k = 0; k < 13; ++k) {
            uint32_t bits;
            std::memcpy(&bits, s + k, 4);
            hash = (hash ^ bits) * 0x100000001B3ull;
        }
    }
    const float* car = &now[size_t(b.car) * 13];
    std::printf("  crash: welds_broken=%d structure_displaced=%d car_stopped_at_z=%.2f top_speed=%.1f joint_stretch_cm=%.1f\n", broken - before,
                displaced, car[2], fastest, worst_stretch * 100);
    std::printf("         under_ground=%d flung_away=%d awake_after_10s=%d fastest_after_10s=%.2f step_ms_p50=%.2f p99=%.2f max=%.2f\n", under, lost,
                api.awake(world), residual, percentile(ms, 0.5), percentile(ms, 0.99), percentile(ms, 1.0));
    std::printf("         structure_shifted_5cm=%d furniture_scattered=%d people_knocked=%d\n", shifted, scattered, hit);
    std::printf("  errors=%d hash=%016llx\n", api.errors(world), static_cast<unsigned long long>(hash));
    std::fflush(stdout);
    std::_Exit(0);  // the worlds need no orderly shutdown
}
