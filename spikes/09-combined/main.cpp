// Spike 9: everything in one frame on the upgraded Tel Aviv slice. Streaming,
// physics (Jolt), animated people, cars and cyclists, mesh-shader visibility,
// ray-traced lighting (the hybrid from spike 5). D3D12.
//   combined view  <city.bin> <shader dir>                  fly around
//   combined bench <city.bin> <shader dir> <image dir>      timed flights
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <fstream>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>

#include "shim.h" // the Jolt wrapper from spike 2
#include "../13-building/building.h"

extern "C" { // the PhysX wrapper from spike 2, same shape as Jolt's
void* physx_create(const BodyDesc*, int, const Params*, int);
void physx_step(void*, float);
void physx_state(void*, float*);
void physx_set_velocity(void*, int, float, float, float);
void physx_destroy(void*);
void physx_weld(void*, int, int);
int physx_break_welds(void*, float);
}
static int jolt_break(void* w, float force) { return jolt_break_welds(w, force, 1.0f / 60.0f); }

// PhysX is the default; VALK_PHYSICS=jolt swaps the engine for comparison.
struct PhysicsApi {
    const char* name;
    void* (*create)(const BodyDesc*, int, const Params*, int);
    void (*step)(void*, float);
    void (*state)(void*, float*);
    void (*set_velocity)(void*, int, float, float, float);
    void (*destroy)(void*);
    void (*weld)(void*, int, int);
    int (*break_welds)(void*, float);
    void (*link)(void*, int, int, float, float, float);
    void (*release)(void*, int);
};
static const PhysicsApi& physics_api() {
    static const PhysicsApi jolt{"jolt", jolt_create, jolt_step, jolt_state, jolt_set_velocity, jolt_destroy, jolt_weld, jolt_break, jolt_link, jolt_release};
    static const PhysicsApi physx{"physx", physx_create, physx_step, physx_state, physx_set_velocity, physx_destroy, physx_weld, physx_break_welds, physx_link, physx_release};
    const char* e = std::getenv("VALK_PHYSICS");
    return e && std::strcmp(e, "jolt") == 0 ? jolt : physx;
}

// A stand-in for the rest of a game's processor work: VALK_GAMEWORK=<threads> each do a
// fixed amount of arithmetic every frame, at the same time as the physics step.
struct GameWork {
    std::vector<std::thread> threads;
    std::mutex m;
    std::condition_variable start, done;
    uint64_t generation = 0;
    int running = 0;
    bool stop = false;
    std::chrono::steady_clock::time_point began;
    double last_ms = 0;
    std::atomic<float> sink{0};
    explicit GameWork(int count) {
        for (int i = 0; i < count; ++i) threads.emplace_back([this] {
            uint64_t seen = 0;
            while (true) {
                {
                    std::unique_lock lock(m);
                    start.wait(lock, [&] { return stop || generation != seen; });
                    if (stop) return;
                    seen = generation;
                }
                float x = 1.0f;
                for (int k = 0; k < 4'000'000; ++k) x = x * 0.9999999f + 0.0000002f;
                sink.store(x);
                std::unique_lock lock(m);
                if (--running == 0) {
                    last_ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count();
                    done.notify_all();
                }
            }
        });
    }
    ~GameWork() {
        { std::unique_lock lock(m); stop = true; }
        start.notify_all();
        for (auto& t : threads) t.join();
    }
    double wait() {
        std::unique_lock lock(m);
        done.wait(lock, [&] { return running == 0; });
        return last_ms;
    }
    void kick() {
        wait();
        std::unique_lock lock(m);
        running = int(threads.size());
        began = std::chrono::steady_clock::now();
        ++generation;
        start.notify_all();
    }
};

// Processor time used by this whole program so far, in seconds.
static double process_cpu_seconds() {
    FILETIME created, exited, kernel, user;
    GetProcessTimes(GetCurrentProcess(), &created, &exited, &kernel, &user);
    auto s = [](FILETIME f) { return double((uint64_t(f.dwHighDateTime) << 32) | f.dwLowDateTime) * 1e-7; };
    return s(kernel) + s(user);
}

using Microsoft::WRL::ComPtr;
using ulong = unsigned long;

#define CHECK(x)                                                                          \
    do {                                                                                  \
        if (HRESULT r_ = (x); FAILED(r_)) {                                               \
            std::fprintf(stderr, "%s:%d HRESULT %08lx\n", __FILE__, __LINE__, ulong(r_)); \
            std::exit(1);                                                                 \
        }                                                                                 \
    } while (0)

static uint64_t align_up(uint64_t v, uint64_t a) { return (v + a - 1) / a * a; }
static double now_ms() {
    return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

// ---- Small maths ----

struct Float3 { float x, y, z; };
static Float3 operator+(Float3 a, Float3 b) { return {a.x + b.x, a.y + b.y, a.z + b.z}; }
static Float3 operator-(Float3 a, Float3 b) { return {a.x - b.x, a.y - b.y, a.z - b.z}; }
static Float3 operator*(Float3 a, float s) { return {a.x * s, a.y * s, a.z * s}; }
static float dot(Float3 a, Float3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
static Float3 cross(Float3 a, Float3 b) { return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x}; }
static Float3 normalize(Float3 a) { return a * (1.0f / std::sqrt(std::max(dot(a, a), 1e-12f))); }

struct Mat { float m[3][4] = {{1, 0, 0, 0}, {0, 1, 0, 0}, {0, 0, 1, 0}}; };
static Mat operator*(const Mat& a, const Mat& b) {
    Mat o;
    for (int r = 0; r < 3; ++r)
        for (int c = 0; c < 4; ++c)
            o.m[r][c] = a.m[r][0] * b.m[0][c] + a.m[r][1] * b.m[1][c] + a.m[r][2] * b.m[2][c] + (c == 3 ? a.m[r][3] : 0.0f);
    return o;
}
// Turns about the vertical axis; local +x points along (c, s) in the ground plane.
static Mat place(float x, float y, float z, float c, float s, float scale = 1) {
    Mat o;
    o.m[0][0] = c * scale; o.m[0][2] = -s * scale; o.m[0][3] = x;
    o.m[1][1] = scale; o.m[1][3] = y;
    o.m[2][0] = s * scale; o.m[2][2] = c * scale; o.m[2][3] = z;
    return o;
}
static Mat swing(Float3 pivot, float angle) { // about the local z axis, for limbs
    float c = std::cos(angle), s = std::sin(angle);
    Mat o;
    o.m[0][0] = c; o.m[0][1] = -s; o.m[1][0] = s; o.m[1][1] = c;
    o.m[0][3] = pivot.x - (c * pivot.x - s * pivot.y);
    o.m[1][3] = pivot.y - (s * pivot.x + c * pivot.y);
    return o;
}
static Mat from_quat(const float* p, const float* q) {
    float x = q[0], y = q[1], z = q[2], w = q[3];
    Mat o;
    o.m[0][0] = 1 - 2 * (y * y + z * z); o.m[0][1] = 2 * (x * y - z * w); o.m[0][2] = 2 * (x * z + y * w); o.m[0][3] = p[0];
    o.m[1][0] = 2 * (x * y + z * w); o.m[1][1] = 1 - 2 * (x * x + z * z); o.m[1][2] = 2 * (y * z - x * w); o.m[1][3] = p[1];
    o.m[2][0] = 2 * (x * z - y * w); o.m[2][1] = 2 * (y * z + x * w); o.m[2][2] = 1 - 2 * (x * x + y * y); o.m[2][3] = p[2];
    return o;
}

// ---- Meshes made here ----

struct Vertex { float x, y, z, u, v; };
struct Meshlet { Float3 centre; float radius; uint32_t vertex_first, triangle_first, vertex_count, triangle_count; };
struct MeshData {
    std::vector<Vertex> vertices;
    std::vector<uint32_t> indices, materials;
    uint32_t add(Float3 p, float u = 0, float v = 0) {
        vertices.push_back({p.x, p.y, p.z, u, v});
        return uint32_t(vertices.size() - 1);
    }
    void tri(uint32_t a, uint32_t b, uint32_t c, uint32_t m) {
        indices.insert(indices.end(), {a, b, c});
        materials.push_back(m);
    }
    // A tube from a to b with radius r0 to r1, closed at both ends.
    void tube(Float3 a, Float3 b, float r0, float r1, int sides, int rings, uint32_t m, float bone = 0) {
        Float3 axis = normalize(b - a);
        Float3 side = normalize(cross(axis, std::fabs(axis.y) < 0.9f ? Float3{0, 1, 0} : Float3{1, 0, 0})), other = cross(axis, side);
        uint32_t base = uint32_t(vertices.size());
        for (int j = 0; j <= rings; ++j) {
            float t = float(j) / float(rings);
            Float3 c = a + (b - a) * t;
            float r = r0 + (r1 - r0) * t;
            for (int i = 0; i < sides; ++i) {
                float w = 6.2831853f * float(i) / float(sides);
                add(c + (side * std::cos(w) + other * std::sin(w)) * r, float(i) / float(sides) * 2, bone ? bone : t);
            }
        }
        for (int j = 0; j < rings; ++j)
            for (int i = 0; i < sides; ++i) {
                uint32_t p = base + uint32_t(j * sides + i), q = base + uint32_t(j * sides + (i + 1) % sides);
                tri(p, q, q + uint32_t(sides), m);
                tri(p, q + uint32_t(sides), p + uint32_t(sides), m);
            }
        uint32_t ca = add(a, 0, bone), cb = add(b, 1, bone);
        for (int i = 0; i < sides; ++i) {
            tri(ca, base + uint32_t((i + 1) % sides), base + uint32_t(i), m);
            uint32_t top = base + uint32_t(rings * sides);
            tri(cb, top + uint32_t(i), top + uint32_t((i + 1) % sides), m);
        }
    }
    void ball(Float3 centre, float r, int rows, int columns, uint32_t m, float lumpy = 0, float bone = 0) {
        uint32_t base = uint32_t(vertices.size());
        for (int j = 0; j <= rows; ++j)
            for (int i = 0; i <= columns; ++i) {
                float a = 3.14159265f * float(j) / float(rows), b = 6.2831853f * float(i % columns) / float(columns);
                float k = r * (1 + lumpy * std::sin(float(i % columns) * 5.1f + float(j) * 7.3f));
                add(centre + Float3{std::sin(a) * std::cos(b), std::cos(a), std::sin(a) * std::sin(b)} * k, float(i) / float(columns), bone);
            }
        for (int j = 0; j < rows; ++j)
            for (int i = 0; i < columns; ++i) {
                uint32_t p = base + uint32_t(j * (columns + 1) + i), q = p + uint32_t(columns + 1);
                if (j > 0) tri(p, p + 1, q + 1, m);
                if (j < rows - 1) tri(p, q + 1, q, m);
            }
    }
    void box(Float3 lo, Float3 hi, uint32_t m) {
        auto corner = [&](int i) { return Float3{i & 1 ? hi.x : lo.x, i & 2 ? hi.y : lo.y, i & 4 ? hi.z : lo.z}; };
        const int faces[6][4] = {{0, 1, 3, 2}, {4, 6, 7, 5}, {0, 2, 6, 4}, {1, 5, 7, 3}, {2, 3, 7, 6}, {0, 4, 5, 1}};
        for (auto& f : faces) {
            uint32_t a = add(corner(f[0]), 0, 0), b = add(corner(f[1]), 1, 0), c = add(corner(f[2]), 1, 1), d = add(corner(f[3]), 0, 1);
            tri(a, b, c, m);
            tri(a, c, d, m);
        }
    }
};

enum Material : uint32_t { EARTH = 0, TANK = 6, PANEL = 7, TRUNK = 8, LEAVES = 9, PAINT = 10, SKIN = 11, CLOTH = 12, DARK = 13, WOOD = 14, HEADLIGHT = 15, TAILLIGHT = 17, WATER = 18, STONE = 19, HULL = 22, SAIL = 23, UMBRELLA = 24 };

static MeshData make_tree() {
    MeshData m;
    m.tube({0, 0, 0}, {0, 3.2f, 0}, 0.2f, 0.13f, 7, 2, TRUNK);
    m.ball({0, 4.4f, 0}, 1.4f, 7, 10, LEAVES, 0.3f);
    for (int k = 0; k < 8; ++k) {
        float a = 2.4f * float(k);
        m.ball({1.25f * std::cos(a), 3.6f + 0.28f * float(k % 5), 1.25f * std::sin(a)}, 0.8f, 5, 7, LEAVES, 0.35f);
    }
    return m;
}
static MeshData make_palm() {
    MeshData m;
    m.tube({0, 0, 0}, {0.3f, 7.5f, 0}, 0.24f, 0.16f, 8, 6, TRUNK);
    for (int k = 0; k < 9; ++k) {
        float a = 6.2831853f * float(k) / 9.0f, c = std::cos(a), s = std::sin(a);
        Float3 last_l{0.3f, 7.5f, 0}, last_r = last_l;
        for (int i = 1; i <= 6; ++i) {
            float t = float(i) / 6.0f, out = t * 3.0f, y = 7.5f + 1.6f * t - 2.6f * t * t, w = 0.45f * std::sin(3.14159f * std::min(t, 0.92f));
            Float3 l{0.3f + c * out - s * w, y, s * out + c * w}, r{0.3f + c * out + s * w, y, s * out - c * w};
            uint32_t p = m.add(last_l), q = m.add(last_r), u = m.add(r), v = m.add(l);
            m.tri(p, q, u, LEAVES);
            m.tri(p, u, v, LEAVES);
            last_l = l;
            last_r = r;
        }
    }
    return m;
}
static MeshData make_tank() {
    MeshData m;
    m.box({-0.45f, 0, -0.35f}, {-0.35f, 0.45f, 0.35f}, DARK);
    m.box({0.35f, 0, -0.35f}, {0.45f, 0.45f, 0.35f}, DARK);
    m.tube({0, 0.45f, 0}, {0, 1.55f, 0}, 0.42f, 0.42f, 12, 1, TANK);
    m.ball({0, 1.55f, 0}, 0.3f, 4, 8, TANK);
    return m;
}
static MeshData make_panel() {
    MeshData m;
    uint32_t a = m.add({-0.9f, 0.25f, -0.6f}, 0, 0), b = m.add({0.9f, 0.25f, -0.6f}, 1, 0), c = m.add({0.9f, 0.95f, 0.6f}, 1, 1), d = m.add({-0.9f, 0.95f, 0.6f}, 0, 1);
    m.tri(a, b, c, PANEL);
    m.tri(a, c, d, PANEL);
    m.box({-0.9f, 0, 0.5f}, {-0.82f, 0.9f, 0.58f}, DARK);
    m.box({0.82f, 0, 0.5f}, {0.9f, 0.9f, 0.58f}, DARK);
    return m;
}
static MeshData make_fountain() {
    MeshData m;
    const int n = 48;
    for (int i = 0; i < n; ++i) {
        float a = 6.2831853f * float(i) / n, b = 6.2831853f * float(i + 1) / n;
        auto at = [&](float r, float y, float w) { return Float3{r * std::cos(w), y, r * std::sin(w)}; };
        auto quad = [&](Float3 p, Float3 q, Float3 r, Float3 s, uint32_t mat) {
            uint32_t i0 = m.add(p), i1 = m.add(q), i2 = m.add(r), i3 = m.add(s);
            m.tri(i0, i1, i2, mat);
            m.tri(i0, i2, i3, mat);
        };
        quad(at(9, 0, a), at(9, 0, b), at(9, 0.7f, b), at(9, 0.7f, a), STONE);
        quad(at(9, 0.7f, a), at(9, 0.7f, b), at(8.3f, 0.7f, b), at(8.3f, 0.7f, a), STONE);
        quad(at(8.3f, 0.7f, a), at(8.3f, 0.7f, b), at(8.3f, 0.4f, b), at(8.3f, 0.4f, a), STONE);
        quad(at(8.3f, 0.55f, a), at(8.3f, 0.55f, b), at(1.2f, 0.55f, b), at(1.2f, 0.55f, a), WATER);
    }
    m.tube({0, 0, 0}, {0, 2.4f, 0}, 1.2f, 0.7f, 20, 1, STONE);
    m.ball({0, 3.0f, 0}, 0.8f, 8, 16, STONE);
    return m;
}
// A hull: pointed at the bow (+x), flat at the stern.
static void hull(MeshData& m, float length, float beam, float depth) {
    const float xs[5] = {-0.5f, -0.2f, 0.15f, 0.38f, 0.5f}, ws[5] = {0.82f, 1.0f, 0.9f, 0.55f, 0.04f};
    uint32_t top[5][2], low[5][2];
    for (int i = 0; i < 5; ++i)
        for (int s = 0; s < 2; ++s) {
            float side = s ? 1.0f : -1.0f;
            top[i][s] = m.add({xs[i] * length, depth, side * ws[i] * beam * 0.5f}, float(i), float(s));
            low[i][s] = m.add({xs[i] * length * 0.93f, -0.1f, side * ws[i] * beam * 0.3f}, float(i), float(s));
        }
    auto quad = [&](uint32_t a, uint32_t b, uint32_t c, uint32_t d, uint32_t mat) { m.tri(a, b, c, mat); m.tri(a, c, d, mat); };
    for (int i = 0; i < 4; ++i) {
        quad(low[i][0], low[i + 1][0], top[i + 1][0], top[i][0], HULL);
        quad(low[i + 1][1], low[i][1], top[i][1], top[i + 1][1], HULL);
        quad(top[i][0], top[i + 1][0], top[i + 1][1], top[i][1], SAIL);
    }
    quad(low[0][1], low[0][0], top[0][0], top[0][1], HULL);
}
static MeshData make_sailboat() {
    MeshData m;
    hull(m, 9.0f, 2.8f, 0.9f);
    m.box({-1.6f, 0.9f, -0.7f}, {0.9f, 1.35f, 0.7f}, SAIL);
    m.tube({0.5f, 0.9f, 0}, {0.5f, 11.5f, 0}, 0.09f, 0.05f, 7, 3, SAIL);
    m.tube({0.5f, 2.3f, 0}, {-3.4f, 2.3f, 0}, 0.06f, 0.06f, 6, 2, SAIL);
    m.tube({-3.3f, 2.4f, 0}, {0.45f, 2.55f, 0}, 0.11f, 0.11f, 6, 2, CLOTH); // the furled sail
    return m;
}
static MeshData make_motorboat() {
    MeshData m;
    hull(m, 7.0f, 2.6f, 1.0f);
    m.box({-1.2f, 1.0f, -0.8f}, {1.0f, 1.9f, 0.8f}, SAIL);
    m.box({-0.9f, 1.3f, -0.83f}, {1.03f, 1.75f, 0.83f}, DARK);
    m.box({-1.5f, 1.9f, -0.85f}, {0.7f, 2.0f, 0.85f}, HULL);
    return m;
}
static MeshData make_umbrella() {
    MeshData m;
    m.tube({0, 0, 0}, {0, 2.2f, 0}, 0.03f, 0.03f, 6, 1, SAIL);
    const int n = 10;
    for (int i = 0; i < n; ++i) {
        float a = 6.2831853f * float(i) / n, b = 6.2831853f * float(i + 1) / n;
        uint32_t tip = m.add({0, 2.45f, 0}), p = m.add({1.4f * std::cos(a), 1.95f, 1.4f * std::sin(a)}), q = m.add({1.4f * std::cos(b), 1.95f, 1.4f * std::sin(b)});
        m.tri(tip, p, q, i % 2 ? uint32_t(SAIL) : uint32_t(UMBRELLA));
    }
    return m;
}
// The sea out to the horizon and plain land beyond the other three edges of the slice.
static MeshData make_surroundings() {
    MeshData m;
    auto plane = [&](float x0, float x1, float z0, float z1, float y, uint32_t mat) {
        uint32_t a = m.add({x0, y, z0}, x0, z0), b = m.add({x1, y, z0}, x1, z0), c = m.add({x1, y, z1}, x1, z1), d = m.add({x0, y, z1}, x0, z1);
        m.tri(a, b, c, mat);
        m.tri(a, c, d, mat);
    };
    // Beyond the slice the shore roughly follows the real coast, as (z, x) points.
    const float north[4][2] = {{-12000, 1500}, {-2100, -360}, {-1440, -480}, {-1024, -500}};
    const float south[4][2] = {{1024, -1190}, {2000, -1800}, {3300, -2680}, {12000, -6500}};
    auto strip = [&](const float (&line)[4][2]) {
        for (int k = 0; k < 3; ++k) {
            float z0 = line[k][0], x0 = line[k][1], z1 = line[k + 1][0], x1 = line[k + 1][1];
            auto quad = [&](Float3 p, Float3 q, Float3 r, Float3 s, uint32_t mat) {
                uint32_t a = m.add(p, p.x, p.z), b = m.add(q, q.x, q.z), c = m.add(r, r.x, r.z), d = m.add(s, s.x, s.z);
                m.tri(a, b, c, mat);
                m.tri(a, c, d, mat);
            };
            quad({-12000, -0.02f, z0}, {x0, -0.02f, z0}, {x1, -0.02f, z1}, {-12000, -0.02f, z1}, WATER);
            quad({x0, -0.05f, z0}, {1024, -0.05f, z0}, {1024, -0.05f, z1}, {x1, -0.05f, z1}, EARTH);
        }
    };
    strip(north);
    strip(south);
    plane(-12000, -1024, -1024, 1024, -0.02f, WATER);
    plane(1024, 12000, -12000, 12000, -0.05f, EARTH);
    return m;
}
static MeshData make_crate() {
    MeshData m;
    m.box({-0.35f, -0.35f, -0.35f}, {0.35f, 0.35f, 0.35f}, WOOD);
    return m;
}
// A box of the lived-in building, or the truck with a dark windscreen band at its front (-z).
static MeshData make_piece(Part part, int shape, const float* h, uint32_t material) {
    MeshData m;
    if (shape == 1)
        m.ball({0, 0, 0}, h[0], 8, 12, material);
    else if (shape == 2)
        m.box({-h[0], -h[1] - h[0], -h[0]}, {h[0], h[1] + h[0], h[0]}, material);
    else
        m.box({-h[0], -h[1], -h[2]}, {h[0], h[1], h[2]}, material);
    if (part == Part::Car) {
        m.box({-h[0] - 0.02f, h[1] * 0.2f, -h[2] - 0.02f}, {h[0] + 0.02f, h[1] * 0.75f, -h[2] + 0.7f}, DARK);
        for (float x : {-1.0f, 1.0f})
            for (float z : {-0.6f, 0.6f}) m.tube({x * (h[0] - 0.1f), -h[1] + 0.35f, z * h[2]}, {x * (h[0] + 0.15f), -h[1] + 0.35f, z * h[2]}, 0.45f, 0.45f, 12, 1, DARK);
    }
    return m;
}

static MeshData make_wrecker() {
    MeshData m;
    m.ball({0, 0, 0}, 0.8f, 10, 16, DARK);
    return m;
}
static MeshData make_car(bool wheels = true) {
    MeshData m;
    m.box({-2.2f, 0.35f, -0.9f}, {2.2f, 0.95f, 0.9f}, PAINT);
    m.box({-1.3f, 0.95f, -0.82f}, {0.8f, 1.55f, 0.82f}, DARK);
    m.box({-1.32f, 1.55f, -0.84f}, {0.82f, 1.62f, 0.84f}, PAINT);
    if (wheels)
        for (float x : {-1.45f, 1.45f})
            for (float z : {-0.92f, 0.92f}) m.tube({x, 0.34f, z - 0.12f}, {x, 0.34f, z + 0.12f}, 0.34f, 0.34f, 12, 1, DARK);
    for (float z : {-0.6f, 0.6f}) {
        m.box({2.2f, 0.62f, z - 0.16f}, {2.23f, 0.78f, z + 0.16f}, HEADLIGHT);
        m.box({-2.23f, 0.62f, z - 0.16f}, {-2.2f, 0.78f, z + 0.16f}, TAILLIGHT);
    }
    return m;
}

// What the vehicle module drives. A wheel turns about its local x axis; bodies are built
// around their centre of mass, facing +z.
static MeshData make_road_wheel(float radius, float width) {
    MeshData m;
    m.tube({-width / 2, 0, 0}, {width / 2, 0, 0}, radius, radius, 14, 1, DARK);
    // A bar across the hub, so that turning shows.
    m.box({-width / 2 - 0.02f, -radius * 0.12f, -radius * 0.6f}, {width / 2 + 0.02f, radius * 0.12f, radius * 0.6f}, HULL);
    return m;
}
static MeshData make_motorcycle() {
    MeshData m;
    m.tube({0, 0.12f, -0.75f}, {0, 0.25f, 0.1f}, 0.07f, 0.09f, 8, 1, DARK);
    m.box({-0.13f, 0.22f, -0.1f}, {0.13f, 0.48f, 0.45f}, PAINT);
    m.box({-0.11f, 0.33f, -0.65f}, {0.11f, 0.43f, -0.1f}, DARK);
    for (float x : {-0.09f, 0.09f}) m.tube({x, 0.62f, 0.52f}, {x, -0.05f, 0.76f}, 0.03f, 0.03f, 6, 1, HULL);
    m.tube({-0.32f, 0.66f, 0.48f}, {0.32f, 0.66f, 0.48f}, 0.025f, 0.025f, 6, 1, DARK);
    m.box({-0.07f, 0.5f, 0.56f}, {0.07f, 0.62f, 0.62f}, HEADLIGHT);
    // The rider, each part starting inside the one before so that no gaps show.
    m.tube({0, 0.43f, -0.33f}, {0, 0.98f, 0.06f}, 0.16f, 0.18f, 8, 1, CLOTH); // body
    m.tube({0, 0.95f, 0.04f}, {0, 1.14f, 0.11f}, 0.07f, 0.06f, 8, 1, SKIN);   // neck
    m.ball({0, 1.2f, 0.13f}, 0.14f, 8, 12, DARK);                             // helmet
    for (float x : {-1.0f, 1.0f}) {
        m.tube({x * 0.14f, 0.9f, 0.03f}, {x * 0.29f, 0.67f, 0.47f}, 0.065f, 0.045f, 6, 1, CLOTH);  // arm
        m.tube({x * 0.09f, 0.45f, -0.3f}, {x * 0.22f, 0.45f, 0.1f}, 0.1f, 0.08f, 6, 1, CLOTH);     // thigh
        m.tube({x * 0.22f, 0.46f, 0.09f}, {x * 0.2f, 0.06f, 0.14f}, 0.08f, 0.05f, 6, 1, CLOTH);    // shin
        m.box({x * 0.2f - 0.06f, 0.0f, 0.07f}, {x * 0.2f + 0.06f, 0.09f, 0.3f}, DARK);             // boot
    }
    return m;
}
static MeshData make_battle_tank() {
    MeshData m;
    m.box({-1.35f, 0.05f, -3.2f}, {1.35f, 1.0f, 3.2f}, LEAVES);
    for (float x : {-1.7f, 1.7f}) m.box({x - 0.35f, 0.82f, -3.3f}, {x + 0.35f, 0.92f, 3.3f}, LEAVES);
    m.box({-1.0f, 1.0f, -1.4f}, {1.0f, 1.65f, 0.9f}, LEAVES);
    m.tube({0, 1.35f, 0.9f}, {0, 1.4f, 4.3f}, 0.13f, 0.11f, 10, 1, DARK);
    for (float x : {-0.9f, 0.9f}) m.box({x - 0.15f, 0.55f, 3.2f}, {x + 0.15f, 0.75f, 3.24f}, HEADLIGHT);
    return m;
}

// People are rigid parts on seven bones: 0 body, 1-2 arms, 3/5 thighs, 4/6 shins.
static MeshData make_person() {
    MeshData m;
    auto part = [&](Float3 a, Float3 b, float r0, float r1, uint32_t mat, int bone) { m.tube(a, b, r0, r1, 10, 4, mat, float(bone) + 0.001f); };
    part({0, 0.92f, 0}, {0, 1.50f, 0}, 0.15f, 0.20f, CLOTH, 0);
    part({0, 1.50f, 0}, {0, 1.60f, 0}, 0.06f, 0.05f, SKIN, 0);
    m.ball({0, 1.70f, 0}, 0.12f, 8, 12, SKIN, 0, 0.001f);
    for (int side = 0; side < 2; ++side) {
        float z = side ? -0.25f : 0.25f;
        part({0, 1.44f, z}, {0, 0.85f, z * 1.08f}, 0.065f, 0.04f, side ? CLOTH : CLOTH, 1 + side);
        float leg = side ? -0.10f : 0.10f;
        part({0, 0.95f, leg}, {0, 0.52f, leg}, 0.095f, 0.065f, CLOTH | 1u << 8, 3 + side * 2);
        part({0, 0.52f, leg}, {0, 0.09f, leg}, 0.065f, 0.045f, CLOTH | 1u << 8, 4 + side * 2);
        part({-0.02f, 0.05f, leg}, {0.18f, 0.05f, leg}, 0.055f, 0.045f, DARK, 4 + side * 2);
    }
    return m;
}
static void pose(float phase, Mat* bones) {
    float s = std::sin(phase), bend_left = -0.9f * std::max(0.0f, std::cos(phase)), bend_right = -0.9f * std::max(0.0f, -std::cos(phase));
    bones[0] = Mat{};
    bones[0].m[1][3] = 0.025f * std::fabs(std::cos(phase));
    bones[1] = bones[0] * swing({0, 1.44f, 0}, -0.45f * s);
    bones[2] = bones[0] * swing({0, 1.44f, 0}, 0.45f * s);
    bones[3] = bones[0] * swing({0, 0.95f, 0}, 0.5f * s);
    bones[4] = bones[3] * swing({0, 0.52f, 0}, bend_left);
    bones[5] = bones[0] * swing({0, 0.95f, 0}, -0.5f * s);
    bones[6] = bones[5] * swing({0, 0.52f, 0}, bend_right);
}
static MeshData posed(const MeshData& rest, float phase) {
    Mat bones[7];
    pose(phase, bones);
    MeshData out = rest;
    for (auto& v : out.vertices) {
        const Mat& b = bones[int(v.v + 0.5f)];
        Float3 p{v.x, v.y, v.z};
        v.x = b.m[0][0] * p.x + b.m[0][1] * p.y + b.m[0][2] * p.z + b.m[0][3];
        v.y = b.m[1][0] * p.x + b.m[1][1] * p.y + b.m[1][2] * p.z + b.m[1][3];
        v.z = b.m[2][0] * p.x + b.m[2][1] * p.y + b.m[2][2] * p.z + b.m[2][3];
    }
    return out;
}
static MeshData make_cyclist() {
    MeshData m;
    for (float x : {-0.55f, 0.55f}) {
        const int n = 16;
        for (int i = 0; i < n; ++i) {
            float a = 6.2831853f * float(i) / n, b = 6.2831853f * float(i + 1) / n;
            m.tube({x + 0.34f * std::cos(a), 0.34f + 0.34f * std::sin(a), 0}, {x + 0.34f * std::cos(b), 0.34f + 0.34f * std::sin(b), 0}, 0.025f, 0.025f, 5, 1, DARK);
        }
    }
    auto tube = [&](Float3 a, Float3 b, float r, uint32_t mat) { m.tube(a, b, r, r, 8, 2, mat); };
    tube({-0.55f, 0.34f, 0}, {-0.1f, 0.34f, 0}, 0.025f, PAINT);
    tube({-0.1f, 0.34f, 0}, {-0.22f, 0.85f, 0}, 0.025f, PAINT);
    tube({-0.55f, 0.34f, 0}, {-0.22f, 0.85f, 0}, 0.02f, PAINT);
    tube({-0.1f, 0.34f, 0}, {0.42f, 0.9f, 0}, 0.025f, PAINT);
    tube({-0.22f, 0.85f, 0}, {0.42f, 0.9f, 0}, 0.025f, PAINT);
    tube({0.55f, 0.34f, 0}, {0.38f, 1.05f, 0}, 0.025f, PAINT);
    tube({0.38f, 1.05f, -0.22f}, {0.38f, 1.05f, 0.22f}, 0.018f, DARK);
    tube({-0.2f, 0.95f, 0}, {0.18f, 1.45f, 0}, 0.16f, CLOTH);
    m.ball({0.28f, 1.67f, 0}, 0.12f, 8, 12, SKIN);
    for (float z : {-0.12f, 0.12f}) {
        tube({-0.2f, 0.95f, z}, {0.12f, 0.70f, z}, 0.075f, CLOTH | 1u << 8);
        tube({0.12f, 0.70f, z}, {-0.04f, 0.30f, z}, 0.055f, CLOTH | 1u << 8);
        tube({0.15f, 1.38f, z * 1.6f}, {0.38f, 1.06f, z * 1.6f}, 0.045f, CLOTH);
    }
    m.box({-0.62f, 0.74f, -0.02f}, {-0.6f, 0.8f, 0.02f}, TAILLIGHT);
    return m;
}

// Greedy meshlets in triangle order: at most 64 vertices and 124 triangles.
struct Meshlets { std::vector<Meshlet> list; std::vector<uint32_t> vertices, triangles; };
static Meshlets build_meshlets(const Vertex* positions, const uint32_t* indices, uint32_t triangles) {
    Meshlets out;
    std::unordered_map<uint32_t, uint32_t> local;
    local.reserve(128);
    Meshlet m{};
    auto close = [&] {
        if (!m.triangle_count) return;
        Float3 lo{1e9f, 1e9f, 1e9f}, hi{-1e9f, -1e9f, -1e9f};
        for (uint32_t i = 0; i < m.vertex_count; ++i) {
            const Vertex& p = positions[out.vertices[m.vertex_first + i]];
            lo = {std::min(lo.x, p.x), std::min(lo.y, p.y), std::min(lo.z, p.z)};
            hi = {std::max(hi.x, p.x), std::max(hi.y, p.y), std::max(hi.z, p.z)};
        }
        m.centre = (lo + hi) * 0.5f;
        Float3 half = (hi - lo) * 0.5f;
        m.radius = std::sqrt(dot(half, half));
        out.list.push_back(m);
        m = {{}, 0, uint32_t(out.vertices.size()), uint32_t(out.triangles.size()), 0, 0};
        local.clear();
    };
    for (uint32_t t = 0; t < triangles; ++t) {
        uint32_t fresh = 0;
        for (int k = 0; k < 3; ++k) fresh += !local.count(indices[t * 3 + k]);
        if (m.vertex_count + fresh > 64 || m.triangle_count == 124) close();
        uint32_t corner[3];
        for (int k = 0; k < 3; ++k) {
            uint32_t v = indices[t * 3 + k];
            auto [it, added] = local.try_emplace(v, m.vertex_count);
            if (added) {
                out.vertices.push_back(v);
                ++m.vertex_count;
            }
            corner[k] = it->second;
        }
        out.triangles.push_back(corner[0] | corner[1] << 8 | corner[2] << 16);
        ++m.triangle_count;
    }
    close();
    return out;
}

// One mesh as the GPU sees it: a single buffer holding everything.
struct Packed {
    std::vector<std::byte> bytes;
    uint32_t vertices = 0, triangles = 0, meshlets = 0;
    uint32_t index_at = 0, material_at = 0, meshlet_at = 0, meshlet_vertex_at = 0, meshlet_triangle_at = 0;
    float bounds[4]{};
};
static Packed pack(const Vertex* vertices, uint32_t nv, const uint32_t* indices, const uint32_t* materials, uint32_t nt) {
    Packed p;
    Meshlets m = build_meshlets(vertices, indices, nt);
    p.vertices = nv;
    p.triangles = nt;
    p.meshlets = uint32_t(m.list.size());
    auto put = [&](const void* data, size_t bytes) {
        size_t at = align_up(p.bytes.size(), 16);
        p.bytes.resize(at + bytes);
        std::memcpy(p.bytes.data() + at, data, bytes);
        return uint32_t(at);
    };
    put(vertices, nv * sizeof(Vertex));
    p.index_at = put(indices, nt * 12ull);
    p.material_at = put(materials, nt * 4ull);
    p.meshlet_at = put(m.list.data(), m.list.size() * sizeof(Meshlet));
    p.meshlet_vertex_at = put(m.vertices.data(), m.vertices.size() * 4);
    p.meshlet_triangle_at = put(m.triangles.data(), m.triangles.size() * 4);
    p.bytes.resize(align_up(p.bytes.size(), 16));
    Float3 lo{1e9f, 1e9f, 1e9f}, hi{-1e9f, -1e9f, -1e9f};
    for (uint32_t i = 0; i < nv; ++i) {
        lo = {std::min(lo.x, vertices[i].x), std::min(lo.y, vertices[i].y), std::min(lo.z, vertices[i].z)};
        hi = {std::max(hi.x, vertices[i].x), std::max(hi.y, vertices[i].y), std::max(hi.z, vertices[i].z)};
    }
    Float3 c = (lo + hi) * 0.5f, h = (hi - lo) * 0.5f;
    p.bounds[0] = c.x; p.bounds[1] = c.y; p.bounds[2] = c.z; p.bounds[3] = std::sqrt(dot(h, h));
    return p;
}
static Packed pack(const MeshData& m) {
    return pack(m.vertices.data(), uint32_t(m.vertices.size()), m.indices.data(), m.materials.data(), uint32_t(m.materials.size()));
}

// ---- Device ----

struct Buffer {
    ComPtr<ID3D12Resource> res;
    D3D12_GPU_VIRTUAL_ADDRESS address{};
    std::byte* ptr{};
};
enum class Memory { Device, Upload, Readback };

struct Gpu {
    ComPtr<ID3D12Device5> device;
    ComPtr<ID3D12Device2> device2;
    ComPtr<IDXGIFactory6> factory;
    ComPtr<IDXGIAdapter3> adapter;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList6> cmd;
    ComPtr<ID3D12Fence> fence;
    ComPtr<ID3D12QueryHeap> queries;
    ComPtr<ID3D12DescriptorHeap> heap;
    std::vector<uint32_t> free_slots;
    uint32_t next_slot = 16, step = 0; // slots 0..15 are fixed
    Buffer query_readback;
    HANDLE event{};
    mutable uint64_t fence_value{};
    double frequency{};
    std::string name;

    Gpu() {
        CHECK(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
        CHECK(factory->EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IID_PPV_ARGS(&adapter)));
        DXGI_ADAPTER_DESC1 desc;
        adapter->GetDesc1(&desc);
        for (const wchar_t* w = desc.Description; *w; ++w) name += char(*w);
        CHECK(D3D12CreateDevice(adapter.Get(), D3D_FEATURE_LEVEL_12_1, IID_PPV_ARGS(&device)));
        CHECK(device.As(&device2));
        D3D12_COMMAND_QUEUE_DESC qd{D3D12_COMMAND_LIST_TYPE_DIRECT};
        CHECK(device->CreateCommandQueue(&qd, IID_PPV_ARGS(&queue)));
        CHECK(device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&allocator)));
        CHECK(device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator.Get(), nullptr, IID_PPV_ARGS(&cmd)));
        CHECK(cmd->Close());
        CHECK(device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)));
        event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        D3D12_QUERY_HEAP_DESC qh{D3D12_QUERY_HEAP_TYPE_TIMESTAMP, 32, 0};
        CHECK(device->CreateQueryHeap(&qh, IID_PPV_ARGS(&queries)));
        query_readback = buffer(256, Memory::Readback);
        D3D12_DESCRIPTOR_HEAP_DESC hd{D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 8192, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE};
        CHECK(device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&heap)));
        step = device->GetDescriptorHandleIncrementSize(hd.Type);
        uint64_t f;
        CHECK(queue->GetTimestampFrequency(&f));
        frequency = double(f);
    }

    Buffer buffer(uint64_t size, Memory memory, D3D12_RESOURCE_STATES state = D3D12_RESOURCE_STATE_COMMON) const {
        D3D12_HEAP_PROPERTIES props{D3D12_HEAP_TYPE_DEFAULT};
        D3D12_RESOURCE_FLAGS flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        if (memory == Memory::Upload) {
            props.Type = D3D12_HEAP_TYPE_UPLOAD;
            flags = D3D12_RESOURCE_FLAG_NONE;
            state = D3D12_RESOURCE_STATE_GENERIC_READ;
        } else if (memory == Memory::Readback) {
            props.Type = D3D12_HEAP_TYPE_READBACK;
            flags = D3D12_RESOURCE_FLAG_NONE;
            state = D3D12_RESOURCE_STATE_COPY_DEST;
        }
        D3D12_RESOURCE_DESC rd{D3D12_RESOURCE_DIMENSION_BUFFER, 0, align_up(std::max<uint64_t>(size, 16), 256), 1, 1, 1,
                               DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, flags};
        Buffer out;
        CHECK(device->CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &rd, state, nullptr, IID_PPV_ARGS(&out.res)));
        out.address = out.res->GetGPUVirtualAddress();
        if (memory != Memory::Device) CHECK(out.res->Map(0, nullptr, reinterpret_cast<void**>(&out.ptr)));
        return out;
    }

    D3D12_CPU_DESCRIPTOR_HANDLE cpu_slot(uint32_t i) const {
        auto h = heap->GetCPUDescriptorHandleForHeapStart();
        h.ptr += size_t(i) * step;
        return h;
    }
    uint32_t take_slot() {
        if (!free_slots.empty()) {
            uint32_t s = free_slots.back();
            free_slots.pop_back();
            return s;
        }
        return next_slot++;
    }
    void raw_srv(uint32_t slot, const Buffer& b, uint64_t bytes) const {
        D3D12_SHADER_RESOURCE_VIEW_DESC d{DXGI_FORMAT_R32_TYPELESS, D3D12_SRV_DIMENSION_BUFFER, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
        d.Buffer = {0, UINT(bytes / 4), 0, D3D12_BUFFER_SRV_FLAG_RAW};
        device->CreateShaderResourceView(b.res.Get(), &d, cpu_slot(slot));
    }
    void raw_uav(uint32_t slot, const Buffer& b, uint64_t bytes) const {
        D3D12_UNORDERED_ACCESS_VIEW_DESC d{DXGI_FORMAT_R32_TYPELESS, D3D12_UAV_DIMENSION_BUFFER};
        d.Buffer = {0, UINT(bytes / 4), 0, 0, D3D12_BUFFER_UAV_FLAG_RAW};
        device->CreateUnorderedAccessView(b.res.Get(), nullptr, &d, cpu_slot(slot));
    }

    void submit(const std::function<void()>& record) const {
        CHECK(allocator->Reset());
        CHECK(cmd->Reset(allocator.Get(), nullptr));
        record();
        CHECK(cmd->Close());
        ID3D12CommandList* lists[] = {cmd.Get()};
        queue->ExecuteCommandLists(1, lists);
        CHECK(queue->Signal(fence.Get(), ++fence_value));
        CHECK(fence->SetEventOnCompletion(fence_value, event));
        WaitForSingleObject(event, INFINITE);
        CHECK(device->GetDeviceRemovedReason());
    }
    Buffer upload(const void* data, size_t bytes) const {
        Buffer staging = buffer(bytes, Memory::Upload);
        std::memcpy(staging.ptr, data, bytes);
        Buffer out = buffer(bytes, Memory::Device);
        submit([&] { cmd->CopyBufferRegion(out.res.Get(), 0, staging.res.Get(), 0, bytes); });
        return out;
    }
    void barrier() const {
        D3D12_RESOURCE_BARRIER b{};
        b.Type = D3D12_RESOURCE_BARRIER_TYPE_UAV;
        cmd->ResourceBarrier(1, &b);
    }
    static D3D12_RESOURCE_BARRIER transition(ID3D12Resource* r, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to) {
        D3D12_RESOURCE_BARRIER b{};
        b.Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
        b.Transition = {r, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, from, to};
        return b;
    }
};

// A mesh on the GPU with its ray tracing structure.
struct Mesh {
    Buffer data, blas;
    uint32_t srv = 0, bytes = 0;
    Packed info; // offsets and counts; bytes emptied after upload
};

static D3D12_RAYTRACING_GEOMETRY_DESC geometry_of(const Mesh& m) {
    D3D12_RAYTRACING_GEOMETRY_DESC g{};
    g.Type = D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES;
    g.Flags = D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE;
    g.Triangles = {0, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32_FLOAT, m.info.triangles * 3, m.info.vertices,
                   m.data.address + m.info.index_at, {m.data.address, sizeof(Vertex)}};
    return g;
}
static D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS bottom_inputs(const D3D12_RAYTRACING_GEOMETRY_DESC* g,
                                                                          D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS flags) {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS in{};
    in.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL;
    in.Flags = flags;
    in.NumDescs = 1;
    in.pGeometryDescs = g;
    return in;
}
constexpr auto STATIC_FLAGS = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
constexpr auto SKINNED_FLAGS = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE | D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD);

// Creates the buffers for a mesh and fills the upload; the caller records the copy and build.
struct Pending { Mesh mesh; Buffer staging, scratch; };
static Pending prepare(const Gpu& g, Packed p, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS flags) {
    Pending out;
    out.mesh.bytes = uint32_t(p.bytes.size());
    out.staging = g.buffer(p.bytes.size(), Memory::Upload);
    std::memcpy(out.staging.ptr, p.bytes.data(), p.bytes.size());
    out.mesh.data = g.buffer(p.bytes.size(), Memory::Device);
    p.bytes.clear();
    p.bytes.shrink_to_fit();
    out.mesh.info = std::move(p);
    auto geo = geometry_of(out.mesh);
    auto in = bottom_inputs(&geo, flags);
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
    g.device->GetRaytracingAccelerationStructurePrebuildInfo(&in, &info);
    // Own buffer per structure: slices of one big buffer built 20-60x slower (spike 6).
    out.mesh.blas = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
    out.scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
    return out;
}
static void record_copy_and_build(const Gpu& g, Pending& p, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS flags) {
    auto* c = g.cmd.Get();
    c->CopyBufferRegion(p.mesh.data.res.Get(), 0, p.staging.res.Get(), 0, p.mesh.bytes);
    auto b = Gpu::transition(p.mesh.data.res.Get(), D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    c->ResourceBarrier(1, &b);
    auto geo = geometry_of(p.mesh);
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
    d.Inputs = bottom_inputs(&geo, flags);
    d.DestAccelerationStructureData = p.mesh.blas.address;
    d.ScratchAccelerationStructureData = p.scratch.address;
    c->BuildRaytracingAccelerationStructure(&d, 0, nullptr);
    g.barrier();
}
static std::vector<Mesh> upload_meshes(Gpu& g, std::vector<Packed> packed, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS flags) {
    std::vector<Mesh> out;
    for (size_t first = 0; first < packed.size(); first += 32) {
        std::vector<Pending> batch;
        for (size_t i = first; i < std::min(first + 32, packed.size()); ++i) batch.push_back(prepare(g, std::move(packed[i]), flags));
        g.submit([&] {
            for (auto& p : batch) record_copy_and_build(g, p, flags);
        });
        for (auto& p : batch) {
            p.mesh.srv = g.take_slot();
            g.raw_srv(p.mesh.srv, p.mesh.data, p.mesh.bytes);
            out.push_back(std::move(p.mesh));
        }
    }
    return out;
}

// ---- City file ----

struct Light { Float3 pos; float radius; Float3 color; float pad; };
struct Route {
    std::vector<std::array<float, 2>> points;
    std::vector<float> at;
    float speed{}, offset{};
    void finish() {
        at.assign(1, 0.0f);
        for (size_t i = 1; i < points.size(); ++i)
            at.push_back(at.back() + std::hypot(points[i][0] - points[i - 1][0], points[i][1] - points[i - 1][1]));
    }
    // Position and heading at distance s, going back and forth, keeping to the right.
    std::array<float, 4> sample(float s, float keep = 1.8f) const {
        float total = std::max(at.back(), 1.0f), m = std::fmod(s, 2 * total);
        bool back = m > total;
        float d = back ? 2 * total - m : m;
        size_t i = size_t(std::upper_bound(at.begin(), at.end(), d) - at.begin());
        i = std::clamp<size_t>(i, 1, points.size() - 1);
        auto a = points[i - 1], b = points[i];
        float len = std::max(at[i] - at[i - 1], 1e-4f), t = std::clamp((d - at[i - 1]) / len, 0.0f, 1.0f);
        float c = (b[0] - a[0]) / len, sn = (b[1] - a[1]) / len;
        if (back) { c = -c; sn = -sn; }
        return {a[0] + (b[0] - a[0]) * t - sn * keep, a[1] + (b[1] - a[1]) * t + c * keep, c, sn};
    }
};
#include "fleet.h"

struct ChunkEntry { uint64_t offset; uint32_t vertices, triangles; uint64_t coarse_offset; uint32_t coarse_vertices, coarse_triangles; };
struct Prop { uint32_t kind; float x, y, z, yaw, scale; };
constexpr uint32_t PAYLOAD = 4u << 20;
constexpr int CHUNKS = 256;

struct City {
    std::vector<ChunkEntry> chunks;
    std::vector<Light> lamps;
    std::vector<Route> cars, people, bikes;
    Route camera;
    std::vector<Prop> props;
    explicit City(const std::wstring& path) {
        std::ifstream in(path.c_str(), std::ios::binary);
        auto read = [&](void* p, size_t n) { in.read(static_cast<char*>(p), std::streamsize(n)); };
        uint32_t h[8];
        read(h, sizeof h);
        if (!in || h[0] != 0x31595443 || h[1] != CHUNKS) { std::fprintf(stderr, "bad city file\n"); std::exit(1); }
        chunks.resize(h[1]); props.resize(h[2]); lamps.resize(h[3]); cars.resize(h[4]); people.resize(h[5]); bikes.resize(h[6]);
        read(chunks.data(), chunks.size() * sizeof(ChunkEntry));
        read(lamps.data(), lamps.size() * sizeof(Light));
        for (auto* set : {&cars, &people, &bikes})
            for (auto& r : *set) {
                uint32_t n;
                read(&n, 4); read(&r.speed, 4); read(&r.offset, 4);
                r.points.resize(n);
                read(r.points.data(), n * 8ull);
                r.finish();
            }
        camera.points.resize(h[7]);
        read(camera.points.data(), h[7] * 8ull);
        camera.finish();
        read(props.data(), props.size() * sizeof(Prop));
    }
};

// ---- Streaming: a worker reads chunks past the OS cache and packs them ----

struct Loader {
    const City& city;
    HANDLE file = INVALID_HANDLE_VALUE;
    uint64_t payload_start = 0;
    std::mutex lock;
    std::condition_variable wake;
    std::deque<int> requests;
    std::deque<std::pair<int, Packed>> done;
    std::atomic<bool> quit{false};
    std::atomic<uint64_t> bytes_read{0};
    std::thread worker;

    Loader(const City& city, const std::wstring& path) : city(city) {
        file = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, FILE_FLAG_NO_BUFFERING, nullptr);
        if (file == INVALID_HANDLE_VALUE) { std::fprintf(stderr, "cannot open city file\n"); std::exit(1); }
        LARGE_INTEGER size;
        GetFileSizeEx(file, &size);
        payload_start = uint64_t(size.QuadPart) - uint64_t(PAYLOAD) * CHUNKS;
        worker = std::thread([this] { run(); });
    }
    ~Loader() {
        quit = true;
        wake.notify_all();
        worker.join();
        CloseHandle(file);
    }
    void read(uint64_t at, void* to, uint64_t bytes) { // at, to and bytes all 4096-aligned
        OVERLAPPED o{};
        o.Offset = DWORD(at);
        o.OffsetHigh = DWORD(at >> 32);
        DWORD got = 0;
        if (!ReadFile(file, to, DWORD(bytes), &got, &o) && GetLastError() != ERROR_HANDLE_EOF) {
            std::fprintf(stderr, "read failed %lu\n", GetLastError());
            std::exit(1);
        }
        bytes_read += bytes;
    }
    Packed load(int c, bool coarse, void* scratch) {
        const ChunkEntry& e = city.chunks[c];
        uint64_t at = coarse ? e.coarse_offset : e.offset;
        uint32_t nv = coarse ? e.coarse_vertices : e.vertices, nt = coarse ? e.coarse_triangles : e.triangles;
        uint64_t bytes = nv * sizeof(Vertex) + nt * 16ull;
        read(at, scratch, align_up(bytes, 4096));
        auto* base = static_cast<const std::byte*>(scratch);
        auto* vertices = reinterpret_cast<const Vertex*>(base);
        auto* indices = reinterpret_cast<const uint32_t*>(base + nv * sizeof(Vertex));
        return pack(vertices, nv, indices, indices + nt * 3ull, nt);
    }
    void run() {
        void* scratch = VirtualAlloc(nullptr, 64 << 20, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        while (!quit) {
            int c;
            {
                std::unique_lock hold(lock);
                wake.wait(hold, [&] { return quit || !requests.empty(); });
                if (quit) break;
                c = requests.front();
                requests.pop_front();
            }
            Packed p = load(c, false, scratch);
            read(payload_start + uint64_t(PAYLOAD) * c, scratch, PAYLOAD);
            std::lock_guard hold(lock);
            done.emplace_back(c, std::move(p));
        }
        VirtualFree(scratch, 0, MEM_RELEASE);
    }
};

// ---- Renderer and world ----

struct Instance {
    Mat world, prev;
    uint32_t buffer, vertex_at, index_at, material_at;
    uint32_t meshlet_at, meshlet_vertex_at, meshlet_triangle_at, meshlet_count;
    float bounds[4];
    uint32_t tint;
    float extra_radius;
    uint32_t pad[2];
};
static_assert(sizeof(Instance) == 160);

struct Frame {
    float eye[4], right[4], up[4], forward[4];
    float prev_eye[4], prev_right[4], prev_up[4], prev_forward[4];
    float planes[5][4];
    float sun_dir[4], sun_color[4];
    uint32_t width, height, frame_index, flags;
    float grid_min, grid_cell;
    uint32_t grid_dim, hiz_levels;
    float time, near_plane, exposure, pad;
    uint32_t hiz[14][4];
    float jitter[4];
    uint32_t out_size[4];
};

constexpr float GRID_MIN = -1216.0f, GRID_CELL = 16.0f;
constexpr uint32_t GRID_DIM = 152;
constexpr float LOAD = 450.0f, UNLOAD = 560.0f, DRAW_PROPS = 700.0f;
constexpr int SKINNED = 200, POSES = 8, PILES = 12, CRATES = 100, TIMESTAMPS = 14;
constexpr uint32_t SKY_WIDTH = 1536, SKY_HEIGHT = 512;
static const char* STAGE_NAMES[TIMESTAMPS - 1] = {"skin+refit", "streaming_build", "tlas", "raster", "surfaces+pyramid", "sky",
                                                  "direct", "shadow_filter", "bounce", "denoise", "composite", "exposure+bloom", "antialias"};

struct Camera { Float3 eye; float yaw, pitch; };

// One entry per textured surface, as the shader reads it.
struct Surface { uint32_t colour, normal, arm, flags; float metres; uint32_t size, pad0, pad1; };

// A block-compressed texture from a DDS file. The small mips are always on the GPU; the
// full one is loaded while something close enough to need it is on screen.
struct Texture {
    std::vector<char> dds;
    ComPtr<ID3D12Resource> low, full;
    DXGI_FORMAT format{};
    uint32_t width = 0, height = 0, mips = 0, low_first = 0, slot = 0, wanted_at = 0;
    uint64_t bytes = 0; // of the full one
};

struct Model {
    std::string name;
    MeshData mesh;
    float height = 1;
};

struct FrameTimes {
    double cpu_ms, gpu_ms, physics_ms, stage[TIMESTAMPS - 1];
    uint32_t meshlets, built_chunks, instances;
};

struct World {
    Gpu& g;
    const City& city;
    Loader loader;
    ComPtr<ID3D12RootSignature> root;
    std::map<std::string, ComPtr<ID3D12PipelineState>> pipelines;
    ComPtr<ID3D12PipelineState> raster;
    ComPtr<ID3D12DescriptorHeap> rtv_heap, dsv_heap;
    ComPtr<ID3D12Resource> visibility, depth, textures;

    std::vector<Mesh> coarse, props, poses, skinned;
    Mesh cyclist, car, crate, wrecker, surroundings;
    Mesh vehicle_bodies[VEHICLE_KINDS], vehicle_wheels[VEHICLE_KINDS];
    // Cars and your own vehicles on the vehicle module; kinematic traffic when this is off.
    bool module_traffic = false;
    Fleet fleet;
    std::vector<Wall> walls;
    int walls_open = 0;
    ComPtr<ID3D12Resource> noise, dome;
    int sky_when = -1;
    struct Car { float s = 0, waited = 0; bool hidden = false; std::array<float, 4> pose{}; };
    std::vector<Car> traffic;
    std::vector<uint32_t> boats; // prop indices, so they can bob
    ObstacleGrid kinematic_grid;
    Buffer person_rest;
    uint32_t person_rest_srv = 0;
    std::vector<uint32_t> skinned_uav;
    Buffer skin_scratch;
    uint64_t skin_scratch_step = 0;

    struct Chunk { Mesh mesh; int state = 0; }; // 0 coarse only, 1 loading, 2 detail resident
    std::vector<Chunk> chunks = std::vector<Chunk>(CHUNKS);
    Buffer payload;
    std::vector<ComPtr<ID3D12Resource>> retired; // kept alive until the frame that used them is done

    Buffer frame_cb, instances, tlas_instances, work, lights, cells, cell_lights, bones, tlas, tlas_scratch, hiz, payload_staging;
    Buffer surfaces[2], noisy, history[2], filter_a, filter_b, output, guide, sharp, guide_half, readback, bloom;
    uint32_t first_decor = 0;
    Buffer shadow_raw, shadow_history[2], shadow_out, hdr, taa_history[2];
    uint32_t width = 0, height = 0, out_width = 0, out_height = 0, swap = 0, frame_index = 0;
    uint32_t first_prop = CHUNKS + 1, first_dynamic = 0, instance_count = 0;
    Frame frame{};
    std::vector<Instance> shadow; // CPU copy of the instances, for culling and previous positions
    std::vector<Light> all_lights;
    std::vector<uint32_t> grid_counts, grid_offsets, grid_items;

    void* physics = nullptr;
    std::unique_ptr<GameWork> game_work;
    std::vector<float> body_state;
    std::thread physics_thread;
    double physics_ms = 0;
    float physics_clock = 0;
    int physics_tick = 0;
    static constexpr int BODIES = 1 + PILES * CRATES + PILES;
    // The lived-in building you can drive a truck into (spike 13), on its own cleared lot.
    const Building lived = make_building(true, true);
    std::vector<Mesh> lived_meshes;
    std::vector<int> lived_mesh;      // per building body: which of those meshes
    std::vector<uint32_t> lived_tint; // per building body: clothes and paint colour
    float lot[2] = {0, 0};
    size_t lived_first = 0;
    std::atomic<bool> crash_requested{false};
    bool crashing = false, released = false;
    void crash() { crash_requested = true; }
    void reset_building() {
        if (physics_thread.joinable()) physics_thread.join();
        fleet.destroy();
        physics_api().destroy(physics);
        crashing = released = false;
        physics_tick = 0;
        create_physics();
        if (module_traffic) create_fleet();
    }
    Camera lived_view() const { return {{lot[0] + 8.0f, 5.0f, lot[1] + 24.0f}, std::atan2(-19.0f, -9.0f), 0.02f}; }
    float sim_time = 0;
    int skinned_count = SKINNED;

    World(Gpu& g, const City& city, const std::wstring& path, const std::string& shaders, bool module) : g(g), city(city), loader(city, path) {
        const char* kinematic = std::getenv("VALK_TRAFFIC");
        module_traffic = module && std::strcmp(physics_api().name, "physx") == 0 && !(kinematic && std::strcmp(kinematic, "kinematic") == 0);
        create_pipelines(shaders);
        create_textures();
        load_assets(path.substr(0, path.find_last_of(L"\\/")) + L"/assets/assets.bin");
        create_sky();
        create_meshes();
        create_lived_meshes();
        std::ifstream lot_file(path + L".lot");
        if (!(lot_file >> lot[0] >> lot[1])) std::printf("no lot file next to the city: rebuild city.bin\n");
        create_physics();
        create_scene();
        for (int i = 0; i < 900; ++i) { sim_time += 1.0f / 30.0f; drive(1.0f / 30.0f); }
        if (module_traffic) { // the vehicles start where 30 s of traffic left off
            const char* no_walls = std::getenv("VALK_WALLS");
            if (!(no_walls && std::strcmp(no_walls, "0") == 0)) collect_walls();
            create_fleet();
            std::printf("vehicles=module walls=%zu walls_left_out_on_lanes=%d\n", walls.size(), walls_open);
        }
    }
    ~World() {
        if (physics_thread.joinable()) physics_thread.join();
        fleet.destroy();
        physics_api().destroy(physics);
    }

    static std::vector<char> load_file(const std::string& path) {
        std::ifstream in(path, std::ios::binary | std::ios::ate);
        if (!in) { std::fprintf(stderr, "missing %s\n", path.c_str()); std::exit(1); }
        std::vector<char> data(static_cast<size_t>(in.tellg()));
        in.seekg(0);
        in.read(data.data(), std::streamsize(data.size()));
        return data;
    }

    template <class T> struct alignas(void*) Sub { D3D12_PIPELINE_STATE_SUBOBJECT_TYPE type; T value; };

    void create_pipelines(const std::string& dir) {
        // 0 frame, 1 constants, 2..8 SRVs t0..t6, 9..20 UAVs u0..u11
        std::vector<D3D12_ROOT_PARAMETER> p;
        D3D12_ROOT_PARAMETER x{};
        x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_CBV;
        p.push_back(x);
        x = {};
        x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS;
        x.Constants = {1, 0, 4};
        p.push_back(x);
        for (uint32_t i = 0; i < 7; ++i) {
            x = {};
            x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_SRV;
            x.Descriptor = {i, 0};
            p.push_back(x);
        }
        for (uint32_t i = 0; i < 19; ++i) {
            x = {};
            x.ParameterType = D3D12_ROOT_PARAMETER_TYPE_UAV;
            x.Descriptor = {i, 0};
            p.push_back(x);
        }
        D3D12_STATIC_SAMPLER_DESC sampler{};
        sampler.Filter = D3D12_FILTER_ANISOTROPIC;
        sampler.MaxAnisotropy = 16;
        sampler.AddressU = sampler.AddressV = sampler.AddressW = D3D12_TEXTURE_ADDRESS_MODE_WRAP;
        sampler.MaxLOD = D3D12_FLOAT32_MAX;
        D3D12_ROOT_SIGNATURE_DESC desc{UINT(p.size()), p.data(), 1, &sampler, D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED};
        ComPtr<ID3DBlob> blob, error;
        CHECK(D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &blob, &error));
        CHECK(g.device->CreateRootSignature(0, blob->GetBufferPointer(), blob->GetBufferSize(), IID_PPV_ARGS(&root)));
        for (const char* name : {"reduce", "skin", "resolve", "direct", "bounceHalf", "temporalHalf", "atrousHalf", "composite", "skyUpdate",
                                 "shadowTemporal", "shadowFilter", "taa", "frameStart", "meter", "bloomDown", "bloomUp"}) {
            auto code = load_file(dir + "/" + name + ".dxil");
            D3D12_COMPUTE_PIPELINE_STATE_DESC pd{};
            pd.pRootSignature = root.Get();
            pd.CS = {code.data(), code.size()};
            CHECK(g.device->CreateComputePipelineState(&pd, IID_PPV_ARGS(&pipelines[name])));
        }
        auto as = load_file(dir + "/amplify.dxil"), ms = load_file(dir + "/mesh.dxil"), ps = load_file(dir + "/pixel.dxil");
        D3D12_RASTERIZER_DESC rs{};
        rs.FillMode = D3D12_FILL_MODE_SOLID;
        rs.CullMode = D3D12_CULL_MODE_NONE;
        rs.DepthClipEnable = TRUE;
        D3D12_DEPTH_STENCIL_DESC ds{};
        ds.DepthEnable = TRUE;
        ds.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
        ds.DepthFunc = D3D12_COMPARISON_FUNC_GREATER;
        D3D12_RT_FORMAT_ARRAY formats{};
        formats.NumRenderTargets = 1;
        formats.RTFormats[0] = DXGI_FORMAT_R32G32_UINT;
        struct {
            Sub<ID3D12RootSignature*> root;
            Sub<D3D12_SHADER_BYTECODE> as, ms, ps;
            Sub<D3D12_RASTERIZER_DESC> rs;
            Sub<D3D12_DEPTH_STENCIL_DESC> ds;
            Sub<D3D12_RT_FORMAT_ARRAY> rtv;
            Sub<DXGI_FORMAT> dsv;
        } stream{{D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.Get()},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_AS, {as.data(), as.size()}},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, {ms.data(), ms.size()}},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, {ps.data(), ps.size()}},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, rs},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, ds},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, formats},
                 {D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, DXGI_FORMAT_D32_FLOAT}};
        D3D12_PIPELINE_STATE_STREAM_DESC sd{sizeof stream, &stream};
        CHECK(g.device2->CreatePipelineState(&sd, IID_PPV_ARGS(&raster)));
        D3D12_DESCRIPTOR_HEAP_DESC hd{D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
        CHECK(g.device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&rtv_heap)));
        hd = {D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1};
        CHECK(g.device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&dsv_heap)));
    }

    // ---- Downloaded textures and models, and the streaming of their sharp mips ----
    std::vector<Texture> images;
    std::vector<Surface> surfaces_table;
    std::vector<std::array<int, 3>> surface_images;
    std::vector<Model> models;
    std::vector<Mesh> model_meshes;
    Buffer materials_buffer, stats, stats_readback, stats_clear;
    uint64_t texture_budget = 192ull << 20, texture_resident = 0, texture_low = 0;
    uint32_t texture_loads = 0, texture_evictions = 0;
    float exposure = 1, average_light = 0;
    int exposure_when = -1;

    // Puts mips [first, mips) of a DDS on the GPU.
    ComPtr<ID3D12Resource> make_texture(const Texture& tex, uint32_t first) const {
        const uint32_t w = std::max(tex.width >> first, 1u), h = std::max(tex.height >> first, 1u), mips = tex.mips - first;
        D3D12_HEAP_PROPERTIES heap{D3D12_HEAP_TYPE_DEFAULT};
        D3D12_RESOURCE_DESC rd{D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, w, h, 1, UINT16(mips), tex.format, {1, 0}};
        ComPtr<ID3D12Resource> out;
        CHECK(g.device->CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &rd, D3D12_RESOURCE_STATE_COPY_DEST, nullptr, IID_PPV_ARGS(&out)));
        std::vector<D3D12_PLACED_SUBRESOURCE_FOOTPRINT> at(mips);
        std::vector<UINT> rows(mips);
        std::vector<UINT64> row_bytes(mips);
        UINT64 total = 0;
        g.device->GetCopyableFootprints(&rd, 0, mips, 0, at.data(), rows.data(), row_bytes.data(), &total);
        Buffer staging = g.buffer(total, Memory::Upload);
        size_t source = 148; // past the DDS headers
        for (uint32_t m = 0; m < tex.mips; ++m) {
            const size_t blocks_w = (std::max(tex.width >> m, 1u) + 3) / 4, blocks_h = (std::max(tex.height >> m, 1u) + 3) / 4;
            if (m >= first)
                for (size_t y = 0; y < blocks_h; ++y)
                    std::memcpy(staging.ptr + at[m - first].Offset + y * at[m - first].Footprint.RowPitch, tex.dds.data() + source + y * blocks_w * 16,
                                blocks_w * 16);
            source += blocks_w * blocks_h * 16;
        }
        g.submit([&] {
            for (uint32_t m = 0; m < mips; ++m) {
                D3D12_TEXTURE_COPY_LOCATION to{out.Get(), D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
                to.SubresourceIndex = m;
                D3D12_TEXTURE_COPY_LOCATION from{staging.res.Get(), D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
                from.PlacedFootprint = at[m];
                g.cmd->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
            }
            auto b = Gpu::transition(out.Get(), D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
            g.cmd->ResourceBarrier(1, &b);
        });
        return out;
    }
    void describe(const Texture& tex, ID3D12Resource* res) const {
        D3D12_SHADER_RESOURCE_VIEW_DESC sv{tex.format, D3D12_SRV_DIMENSION_TEXTURE2D, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
        sv.Texture2D.MipLevels = UINT(-1);
        g.device->CreateShaderResourceView(res, &sv, g.cpu_slot(tex.slot));
    }

    void load_assets(const std::wstring& file) {
        std::ifstream in(file, std::ios::binary);
        if (!in) { std::fprintf(stderr, "missing assets.bin: run fetch_assets.py\n"); std::exit(1); }
        auto u32 = [&] { uint32_t v = 0; in.read(reinterpret_cast<char*>(&v), 4); return v; };
        char magic[4];
        in.read(magic, 4);
        const uint32_t nt = u32(), nm = u32(), nmodels = u32();
        images.resize(nt);
        for (auto& tex : images) {
            tex.dds.resize(u32());
            in.read(tex.dds.data(), std::streamsize(tex.dds.size()));
            auto at = [&](size_t o) { uint32_t v; std::memcpy(&v, tex.dds.data() + o, 4); return v; };
            tex.height = at(12);
            tex.width = at(16);
            tex.mips = at(28);
            tex.format = DXGI_FORMAT(at(128));
            tex.bytes = tex.dds.size() - 148;
            while ((tex.width >> tex.low_first) > 256) ++tex.low_first;
            tex.low = make_texture(tex, tex.low_first);
            tex.slot = g.take_slot();
            describe(tex, tex.low.Get());
            texture_low += tex.low->GetDesc().Width * tex.low->GetDesc().Height * 4 / 3;
        }
        surfaces_table.resize(nm);
        surface_images.resize(nm);
        for (uint32_t m = 0; m < nm; ++m) {
            const uint32_t colour = u32(), normal = u32(), arm = u32(), flags = u32();
            float metres = 1;
            in.read(reinterpret_cast<char*>(&metres), 4);
            auto slot = [&](uint32_t i) { return i == UINT32_MAX ? UINT32_MAX : images[i].slot; };
            const uint32_t any = colour != UINT32_MAX ? colour : normal != UINT32_MAX ? normal : arm;
            surfaces_table[m] = {slot(colour), slot(normal), slot(arm), flags, metres, any == UINT32_MAX ? 1024u : images[any].width, 0, 0};
            surface_images[m] = {int(colour), int(normal), int(arm)};
        }
        models.resize(nmodels);
        for (auto& model : models) {
            char name[33] = {};
            in.read(name, 32);
            model.name = name;
            const uint32_t nv = u32(), ni = u32();
            float low = 1e9f, high = -1e9f;
            for (uint32_t i = 0; i < nv; ++i) {
                float v[8];
                in.read(reinterpret_cast<char*>(v), sizeof v);
                model.mesh.vertices.push_back({v[0], v[1], v[2], v[6], v[7]});
                low = std::min(low, v[1]);
                high = std::max(high, v[1]);
            }
            for (auto& v : model.mesh.vertices) v.y -= low; // stand on the ground
            model.height = high - low;
            model.mesh.indices.resize(ni);
            in.read(reinterpret_cast<char*>(model.mesh.indices.data()), std::streamsize(ni) * 4);
            model.mesh.materials.resize(ni / 3);
            for (auto& m : model.mesh.materials) m = 26u | u32() << 8;
        }
        if (!in) { std::fprintf(stderr, "assets.bin is cut short\n"); std::exit(1); }

        materials_buffer = g.upload(surfaces_table.data(), surfaces_table.size() * sizeof(Surface));
        D3D12_SHADER_RESOURCE_VIEW_DESC sv{DXGI_FORMAT_UNKNOWN, D3D12_SRV_DIMENSION_BUFFER, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
        sv.Buffer = {0, UINT(surfaces_table.size()), sizeof(Surface), D3D12_BUFFER_SRV_FLAG_NONE};
        g.device->CreateShaderResourceView(materials_buffer.res.Get(), &sv, g.cpu_slot(6));
        const uint64_t bytes = 16 + surfaces_table.size() * 4;
        stats = g.buffer(bytes, Memory::Device);
        g.raw_uav(7, stats, bytes);
        stats_readback = g.buffer(bytes, Memory::Readback);
        if (const char* mb = std::getenv("VALK_TEXTURE_MB")) texture_budget = uint64_t(std::atoi(mb)) << 20;
    }

    // Loads at most one sharp texture per frame, throwing out the longest unused to make room.
    void stream_textures() {
        Texture* next = nullptr;
        for (auto& tex : images)
            if (tex.wanted_at + 2 >= frame_index && frame_index > 1 && !tex.full && tex.low_first > 0) { next = &tex; break; }
        if (!next) return;
        while (texture_resident + next->bytes > texture_budget) {
            Texture* old = nullptr;
            for (auto& tex : images)
                if (tex.full && tex.wanted_at + 30 < frame_index && (!old || tex.wanted_at < old->wanted_at)) old = &tex;
            if (!old) return; // everything resident is in use: stay blurry rather than go over
            describe(*old, old->low.Get());
            old->full.Reset();
            texture_resident -= old->bytes;
            ++texture_evictions;
        }
        next->full = make_texture(*next, 0);
        describe(*next, next->full.Get());
        texture_resident += next->bytes;
        ++texture_loads;
    }

    // What the last frame reported: how bright it was, and which surfaces need their sharp mips.
    void read_stats(float dt, int when) {
        const auto* v = reinterpret_cast<const uint32_t*>(stats_readback.ptr);
        if (v[1]) {
            average_light = std::exp2(float(v[0]) / 256.0f / float(v[1]) - 12.0f);
            // Bright scenes are shown bright and dark ones stay darker (Krawczyk's key).
            const float key = 1.03f - 2.0f / (2.0f + std::log10(average_light + 1.0f));
            const float target = std::clamp(exposure_scale * key / std::max(average_light, 1e-4f), 0.25f, 6.0f);
            if (exposure_when != when) { exposure = target; exposure_when = when; }
            else exposure += (target - exposure) * (dt > 0 ? 1.0f - std::exp(-dt * 1.5f) : 0.05f);
        }
        for (size_t m = 0; m < surfaces_table.size(); ++m) {
            const uint32_t mip = v[4 + m];
            if (mip == UINT32_MAX) continue;
            for (int i : surface_images[m])
                if (i >= 0 && mip < images[size_t(i)].low_first) images[size_t(i)].wanted_at = frame_index;
        }
    }
    float exposure_scale = 1.6f;

    // Eight 1024 x 1024 surface textures with mips, all generated here.
    void create_textures() {
        constexpr uint32_t SIZE = 1024, LAYERS = 8, MIPS = 11;
        auto hash = [](uint32_t x, uint32_t y, uint32_t s) {
            uint32_t h = x * 374761393u + y * 668265263u + s * 2246822519u;
            h = (h ^ (h >> 13)) * 1274126177u;
            return float((h ^ (h >> 16)) & 0xffff) / 65535.0f;
        };
        auto value = [&](float x, float y, uint32_t cells, uint32_t s) { // tiling value noise
            float fx = x * float(cells), fy = y * float(cells);
            uint32_t ix = uint32_t(fx), iy = uint32_t(fy);
            float tx = fx - float(ix), ty = fy - float(iy);
            tx = tx * tx * (3 - 2 * tx);
            ty = ty * ty * (3 - 2 * ty);
            auto at = [&](uint32_t a, uint32_t b) { return hash(a % cells, b % cells, s); };
            float top = at(ix, iy) + (at(ix + 1, iy) - at(ix, iy)) * tx, low = at(ix, iy + 1) + (at(ix + 1, iy + 1) - at(ix, iy + 1)) * tx;
            return top + (low - top) * ty;
        };
        std::vector<std::vector<uint8_t>> pixels(LAYERS * MIPS);
        for (uint32_t layer = 0; layer < LAYERS; ++layer) {
            auto& base = pixels[layer * MIPS];
            base.resize(SIZE * SIZE * 4);
            for (uint32_t y = 0; y < SIZE; ++y)
                for (uint32_t x = 0; x < SIZE; ++x) {
                    float u = float(x) / SIZE, v = float(y) / SIZE;
                    float fine = hash(x, y, layer), mid = value(u, v, 64, layer + 1), big = value(u, v, 8, layer + 2), k = 1;
                    float tint[3] = {1, 1, 1};
                    switch (layer) {
                    case 0: k = 0.93f + 0.06f * fine + 0.10f * (mid - 0.5f) - 0.22f * std::max(0.0f, value(u * 1.0f, v * 0.15f, 32, 9) - 0.55f); break; // plaster with streaks
                    case 1: k = 0.7f + 0.3f * mid + 0.4f * (big - 0.5f) + 0.15f * fine; break;                                                     // earth, stone
                    case 2: k = 0.75f + 0.5f * fine * fine + 0.2f * (big - 0.5f); break;                                                           // asphalt
                    case 3: { // pavers, staggered
                        uint32_t row = y / 64, shift = row % 2 * 64;
                        bool joint = y % 64 < 4 || (x + shift) % 128 < 4;
                        k = joint ? 0.6f : 0.85f + 0.3f * hash((x + shift) / 128, row, 5) + 0.08f * fine;
                        break;
                    }
                    case 4: k = 0.85f + 0.15f * mid + 0.3f * (value(u, v, 4, 11) - 0.5f) + 0.08f * fine; break;                                    // roof
                    case 5: k = 0.35f + 1.3f * value(u, v, 48, 12) * value(u, v, 96, 13) + 0.3f * fine; break;                                     // foliage
                    case 6: k = 0.8f + 0.25f * value(u, v * 0.12f, 128, 14) + (x % 128 < 5 ? -0.35f : 0.0f) + 0.1f * fine; break;                    // wood
                    default: k = 0.96f + 0.04f * fine + 0.06f * (big - 0.5f); break;                                                               // paint, metal
                    }
                    for (int c = 0; c < 3; ++c) base[(y * SIZE + x) * 4 + c] = uint8_t(std::clamp(k * tint[c] * 127.5f, 0.0f, 255.0f));
                    base[(y * SIZE + x) * 4 + 3] = 255;
                }
            for (uint32_t m = 1; m < MIPS; ++m) {
                uint32_t s = SIZE >> m;
                auto& from = pixels[layer * MIPS + m - 1];
                auto& to = pixels[layer * MIPS + m];
                to.resize(size_t(s) * s * 4);
                for (uint32_t y = 0; y < s; ++y)
                    for (uint32_t x = 0; x < s; ++x)
                        for (int c = 0; c < 4; ++c) {
                            auto at = [&](uint32_t a, uint32_t b) { return uint32_t(from[(b * s * 2 + a) * 4 + c]); };
                            to[(y * s + x) * 4 + c] = uint8_t((at(x * 2, y * 2) + at(x * 2 + 1, y * 2) + at(x * 2, y * 2 + 1) + at(x * 2 + 1, y * 2 + 1)) / 4);
                        }
            }
        }
        D3D12_HEAP_PROPERTIES props_{D3D12_HEAP_TYPE_DEFAULT};
        D3D12_RESOURCE_DESC rd{D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, SIZE, SIZE, LAYERS, MIPS, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}};
        CHECK(g.device->CreateCommittedResource(&props_, D3D12_HEAP_FLAG_NONE, &rd, D3D12_RESOURCE_STATE_COPY_DEST, nullptr, IID_PPV_ARGS(&textures)));
        std::vector<D3D12_PLACED_SUBRESOURCE_FOOTPRINT> at(LAYERS * MIPS);
        std::vector<UINT> rows(LAYERS * MIPS);
        std::vector<UINT64> row_bytes(LAYERS * MIPS);
        UINT64 total = 0;
        g.device->GetCopyableFootprints(&rd, 0, LAYERS * MIPS, 0, at.data(), rows.data(), row_bytes.data(), &total);
        Buffer staging = g.buffer(total, Memory::Upload);
        for (uint32_t s = 0; s < LAYERS * MIPS; ++s)
            for (UINT y = 0; y < rows[s]; ++y)
                std::memcpy(staging.ptr + at[s].Offset + size_t(y) * at[s].Footprint.RowPitch, pixels[s].data() + y * row_bytes[s], row_bytes[s]);
        g.submit([&] {
            for (uint32_t s = 0; s < LAYERS * MIPS; ++s) {
                D3D12_TEXTURE_COPY_LOCATION to{textures.Get(), D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
                to.SubresourceIndex = s;
                D3D12_TEXTURE_COPY_LOCATION from{staging.res.Get(), D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
                from.PlacedFootprint = at[s];
                g.cmd->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
            }
            auto b = Gpu::transition(textures.Get(), D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
            g.cmd->ResourceBarrier(1, &b);
        });
        D3D12_SHADER_RESOURCE_VIEW_DESC sv{DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_SRV_DIMENSION_TEXTURE2DARRAY, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
        sv.Texture2DArray = {0, MIPS, 0, LAYERS};
        g.device->CreateShaderResourceView(textures.Get(), &sv, g.cpu_slot(2));
    }

    // A tiling 128^3 noise volume for the clouds, and the dome the sky is drawn into.
    void create_sky() {
        constexpr uint32_t N = 128;
        std::vector<uint8_t> voxels(size_t(N) * N * N * 2);
        auto hash = [](int x, int y, int z, int s) {
            uint32_t h = uint32_t(x) * 374761393u + uint32_t(y) * 668265263u + uint32_t(z) * 1440662683u + uint32_t(s) * 2246822519u;
            h = (h ^ (h >> 13)) * 1274126177u;
            return float((h ^ (h >> 16)) & 0xffff) / 65535.0f;
        };
        auto value = [&](float x, float y, float z, int cells, int seed) {
            float f[3] = {x * float(cells), y * float(cells), z * float(cells)};
            int i[3];
            for (int a = 0; a < 3; ++a) { i[a] = int(f[a]); f[a] -= float(i[a]); f[a] = f[a] * f[a] * (3 - 2 * f[a]); }
            float sum = 0;
            for (int c = 0; c < 8; ++c) {
                float w = (c & 1 ? f[0] : 1 - f[0]) * (c & 2 ? f[1] : 1 - f[1]) * (c & 4 ? f[2] : 1 - f[2]);
                sum += w * hash((i[0] + (c & 1)) % cells, (i[1] + (c >> 1 & 1)) % cells, (i[2] + (c >> 2 & 1)) % cells, seed);
            }
            return sum;
        };
        auto worley = [&](float x, float y, float z, int cells, int seed) { // 1 at cell points, fading outwards
            float p[3] = {x * float(cells), y * float(cells), z * float(cells)}, best = 9;
            int c[3] = {int(p[0]), int(p[1]), int(p[2])};
            for (int dz = -1; dz <= 1; ++dz)
                for (int dy = -1; dy <= 1; ++dy)
                    for (int dx = -1; dx <= 1; ++dx) {
                        int nx = c[0] + dx, ny = c[1] + dy, nz = c[2] + dz;
                        int wx = (nx + cells) % cells, wy = (ny + cells) % cells, wz = (nz + cells) % cells;
                        float ax = float(nx) + hash(wx, wy, wz, seed) - p[0], ay = float(ny) + hash(wx, wy, wz, seed + 1) - p[1],
                              az = float(nz) + hash(wx, wy, wz, seed + 2) - p[2];
                        best = std::min(best, ax * ax + ay * ay + az * az);
                    }
            return std::max(0.0f, 1.0f - std::sqrt(best));
        };
        std::vector<std::thread> workers;
        const uint32_t count = std::max(1u, std::thread::hardware_concurrency());
        for (uint32_t w = 0; w < count; ++w)
            workers.emplace_back([&, w] {
                for (uint32_t z = w; z < N; z += count)
                    for (uint32_t y = 0; y < N; ++y)
                        for (uint32_t x = 0; x < N; ++x) {
                            float u = float(x) / N, v = float(y) / N, s = float(z) / N;
                            float smooth = value(u, v, s, 4, 1) * 0.55f + value(u, v, s, 8, 2) * 0.27f + value(u, v, s, 16, 3) * 0.12f + value(u, v, s, 32, 4) * 0.06f;
                            float puffs = worley(u, v, s, 4, 10) * 0.65f + worley(u, v, s, 8, 20) * 0.25f + worley(u, v, s, 16, 30) * 0.10f;
                            float fine = worley(u, v, s, 16, 40) * 0.6f + worley(u, v, s, 32, 50) * 0.4f;
                            uint8_t* out = &voxels[((size_t(z) * N + y) * N + x) * 2];
                            out[0] = uint8_t(std::clamp((smooth * 0.55f + puffs * 0.65f - 0.36f) * 2.1f, 0.0f, 1.0f) * 255);
                            out[1] = uint8_t(std::clamp(fine * 1.3f, 0.0f, 1.0f) * 255);
                        }
            });
        for (auto& w : workers) w.join();

        D3D12_HEAP_PROPERTIES heap_props{D3D12_HEAP_TYPE_DEFAULT};
        D3D12_RESOURCE_DESC rd{D3D12_RESOURCE_DIMENSION_TEXTURE3D, 0, N, N, N, 1, DXGI_FORMAT_R8G8_UNORM, {1, 0}};
        CHECK(g.device->CreateCommittedResource(&heap_props, D3D12_HEAP_FLAG_NONE, &rd, D3D12_RESOURCE_STATE_COPY_DEST, nullptr, IID_PPV_ARGS(&noise)));
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT at{};
        UINT64 total = 0;
        g.device->GetCopyableFootprints(&rd, 0, 1, 0, &at, nullptr, nullptr, &total);
        Buffer staging = g.buffer(total, Memory::Upload);
        for (uint32_t z = 0; z < N; ++z)
            for (uint32_t y = 0; y < N; ++y)
                std::memcpy(staging.ptr + (size_t(z) * N + y) * at.Footprint.RowPitch, &voxels[(size_t(z) * N + y) * N * 2], N * 2);
        g.submit([&] {
            D3D12_TEXTURE_COPY_LOCATION to{noise.Get(), D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
            D3D12_TEXTURE_COPY_LOCATION from{staging.res.Get(), D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
            from.PlacedFootprint = at;
            g.cmd->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
            auto b = Gpu::transition(noise.Get(), D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
            g.cmd->ResourceBarrier(1, &b);
        });
        D3D12_SHADER_RESOURCE_VIEW_DESC sv{DXGI_FORMAT_R8G8_UNORM, D3D12_SRV_DIMENSION_TEXTURE3D, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
        sv.Texture3D.MipLevels = 1;
        g.device->CreateShaderResourceView(noise.Get(), &sv, g.cpu_slot(5));

        rd = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, SKY_WIDTH, SKY_HEIGHT, 1, 1, DXGI_FORMAT_R16G16B16A16_FLOAT, {1, 0},
              D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS};
        CHECK(g.device->CreateCommittedResource(&heap_props, D3D12_HEAP_FLAG_NONE, &rd, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, nullptr,
                                                IID_PPV_ARGS(&dome)));
        D3D12_UNORDERED_ACCESS_VIEW_DESC uv{DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_UAV_DIMENSION_TEXTURE2D};
        g.device->CreateUnorderedAccessView(dome.Get(), nullptr, &uv, g.cpu_slot(3));
        sv = {DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_SRV_DIMENSION_TEXTURE2D, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
        sv.Texture2D.MipLevels = 1;
        g.device->CreateShaderResourceView(dome.Get(), &sv, g.cpu_slot(4));
    }

    void create_meshes() {
        std::vector<Packed> list;
        void* scratch = VirtualAlloc(nullptr, 64 << 20, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        for (int c = 0; c < CHUNKS; ++c) list.push_back(loader.load(c, true, scratch));
        VirtualFree(scratch, 0, MEM_RELEASE);
        coarse = upload_meshes(g, std::move(list), STATIC_FLAGS);
        list = {pack(make_tree()),     pack(make_palm()),     pack(make_tank()),      pack(make_panel()),
                pack(make_fountain()), pack(make_sailboat()), pack(make_motorboat()), pack(make_umbrella())};
        props = upload_meshes(g, std::move(list), STATIC_FLAGS);
        list.clear();
        for (auto& model : models) list.push_back(pack(model.mesh));
        model_meshes = upload_meshes(g, std::move(list), STATIC_FLAGS);
        auto person = make_person();
        list.clear();
        for (int i = 0; i < POSES; ++i) list.push_back(pack(posed(person, 6.2831853f * float(i) / POSES)));
        poses = upload_meshes(g, std::move(list), STATIC_FLAGS);
        list = {pack(make_cyclist()), pack(make_car()), pack(make_crate()), pack(make_wrecker()), pack(make_surroundings()),
                pack(make_car(false)), pack(make_motorcycle()), pack(make_battle_tank()),
                pack(make_road_wheel(0.34f, 0.24f)), pack(make_road_wheel(0.31f, 0.09f)), pack(make_road_wheel(0.3f, 0.5f))};
        auto others = upload_meshes(g, std::move(list), STATIC_FLAGS);
        cyclist = std::move(others[0]);
        car = std::move(others[1]);
        crate = std::move(others[2]);
        wrecker = std::move(others[3]);
        surroundings = std::move(others[4]);
        for (int k = 0; k < VEHICLE_KINDS; ++k) {
            vehicle_bodies[k] = std::move(others[size_t(5 + k)]);
            vehicle_wheels[k] = std::move(others[size_t(8 + k)]);
        }
        Packed rest = pack(person);
        list.assign(SKINNED, rest);
        skinned = upload_meshes(g, std::move(list), SKINNED_FLAGS);
        person_rest = g.upload(rest.bytes.data(), rest.bytes.size());
        person_rest_srv = g.take_slot();
        g.raw_srv(person_rest_srv, person_rest, rest.bytes.size());
        for (auto& m : skinned) {
            uint32_t slot = g.take_slot();
            g.raw_uav(slot, m.data, m.bytes);
            skinned_uav.push_back(slot);
        }
        auto geo = geometry_of(skinned[0]);
        auto in = bottom_inputs(&geo, SKINNED_FLAGS);
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
        g.device->GetRaytracingAccelerationStructurePrebuildInfo(&in, &info);
        skin_scratch_step = align_up(std::max<uint64_t>(info.UpdateScratchDataSizeInBytes, 256), 256);
        skin_scratch = g.buffer(skin_scratch_step * SKINNED, Memory::Device);
        bones = g.buffer(SKINNED * 7 * sizeof(Mat), Memory::Upload);
    }

    void create_lived_meshes() {
        std::map<std::array<float, 5>, int> seen;
        std::vector<Packed> list;
        uint32_t person = 0;
        for (size_t i = 0; i < lived.bodies.size(); ++i) {
            const BodyDesc& b = lived.bodies[i];
            const Part part = lived.parts[i];
            uint32_t material = 5; // concrete
            switch (part) {
                case Part::Wall: material = 27 | 2u << 8; break;
                case Part::InnerWall: material = 27; break;
                case Part::Desk: case Part::Table: material = WOOD; break;
                case Part::Shelf: material = TRUNK; break;
                case Part::Chair: case Part::Leg: material = DARK; break;
                case Part::Bed: case Part::Car: material = PAINT; break;
                case Part::Sofa: case Part::Torso: case Part::Arm: material = CLOTH; break;
                case Part::Head: material = SKIN; break;
                default: break;
            }
            if (part == Part::Torso) ++person;
            lived_tint.push_back(is_person(part) ? person * 13 : part == Part::Car ? 2u : part == Part::Bed ? uint32_t(i % 6) : 0u);
            const std::array<float, 5> key{float(b.shape * 100 + int(material & 255)), float(material >> 8), b.half[0], b.half[1], b.half[2]};
            auto [at, fresh] = seen.try_emplace(key, int(list.size()));
            if (fresh) list.push_back(pack(make_piece(part, b.shape, b.half, material)));
            lived_mesh.push_back(at->second);
        }
        lived_meshes = upload_meshes(g, std::move(list), STATIC_FLAGS);
    }

    void create_physics() {
        std::vector<BodyDesc> bodies;
        BodyDesc ground{};
        ground.shape = 0; ground.motion = 0;
        ground.half[0] = 4000; ground.half[1] = 1; ground.half[2] = 4000; // some streets run past the map slice
        ground.pos[1] = -1;
        bodies.push_back(ground);
        for (int p = 0; p < PILES; ++p) {
            auto s = city.camera.sample(0.3f * city.camera.at.back() + 45.0f + float(p) * 37.0f, 3.2f);
            for (int i = 0; i < CRATES; ++i) {
                BodyDesc b{};
                b.shape = 0; b.motion = 2;
                b.half[0] = b.half[1] = b.half[2] = 0.35f;
                b.pos[0] = s[0] + float(i % 10) * 0.72f * s[2] - float(i / 10 % 5) * 0.72f * s[3];
                b.pos[2] = s[1] + float(i % 10) * 0.72f * s[3] + float(i / 10 % 5) * 0.72f * s[2];
                b.pos[1] = 0.36f + float(i / 50) * 0.71f;
                bodies.push_back(b);
            }
        }
        for (int p = 0; p < PILES; ++p) {
            const BodyDesc& first = bodies[1 + size_t(p) * CRATES];
            BodyDesc b{};
            b.shape = 1; b.motion = 2;
            b.half[0] = 0.8f;
            b.pos[0] = first.pos[0] - 9; b.pos[1] = 1.0f; b.pos[2] = first.pos[2] - 9;
            bodies.push_back(b);
        }
        lived_first = bodies.size();
        for (size_t i = 0; i < lived.bodies.size(); ++i) {
            BodyDesc b = lived.bodies[i];
            b.pos[0] += lot[0];
            b.pos[2] += lot[1];
            if (i == 0) { b.half[0] = b.half[1] = b.half[2] = 0.5f; b.pos[1] = -50; } // the city has its own ground
            bodies.push_back(b);
        }
        Params params{};
        params.gravity[1] = -9.81f;
        params.friction = 0.6f;
        params.restitution = 0.1f;
        // Each engine at the settings spike 2 settled on.
        for (auto [k, v] : {std::pair{"JOLT_STEPS", "2"}, {"JOLT_VEL", "8"}, {"JOLT_POS", "1"}, {"JOLT_CAST", "fast"},
                            {"PHYSX_SOLVER", "tgs"}, {"PHYSX_POS", "8"}, {"PHYSX_CCD", "fast"},
                            {"PHYSX_MAXDEPEN", "5"}, {"PHYSICS_SLEEP", "1"}})
            _putenv_s(k, v);
        physics = physics_api().create(bodies.data(), int(bodies.size()), &params, 8);
        const int first = int(lived_first);
        for (auto [a, b] : lived.welds) physics_api().weld(physics, first + a, first + b);
        for (const Link& l : lived.links)
            physics_api().link(physics, first + l.a, first + l.b, l.at[0] + lot[0], l.at[1], l.at[2] + lot[1]);
        if (const char* n = std::getenv("VALK_GAMEWORK")) game_work = std::make_unique<GameWork>(std::atoi(n));
        std::printf("physics=%s wait=%s gamework_threads=%zu\n", physics_api().name,
                    std::getenv("PHYSX_WAIT") ? std::getenv("PHYSX_WAIT") : "default", game_work ? game_work->threads.size() : size_t(0));
        body_state.resize(bodies.size() * 13);
        physics_api().state(physics, body_state.data());
    }

    void step_physics(float dt) { // runs on its own thread, alongside the rest of the frame
        double begin = now_ms();
        physics_clock += dt;
        int steps = 0;
        while (physics_clock >= 1.0f / 60.0f && steps < 3) {
            physics_clock -= 1.0f / 60.0f;
            ++steps;
            // Every few seconds another pile gets hit by its ball.
            if (physics_tick % 90 == 0) {
                int p = (physics_tick / 90) % PILES;
                int ball = 1 + PILES * CRATES + p, target = 1 + p * CRATES + CRATES / 2;
                const float* b = &body_state[size_t(ball) * 13];
                const float* t = &body_state[size_t(target) * 13];
                Float3 d = normalize({t[0] - b[0], t[1] - b[1] + 0.5f, t[2] - b[2]});
                physics_api().set_velocity(physics, ball, d.x * 22, d.y * 22, d.z * 22);
            }
            ++physics_tick;
            if (crash_requested.exchange(false)) {
                physics_api().set_velocity(physics, int(lived_first) + lived.car, 0, 0, -16.7f);
                crashing = true;
            }
            if (fleet.host) vh_solve(fleet.host, 1.0f / 60.0f);
            physics_api().step(physics, 1.0f / 60.0f);
            physics_api().break_welds(physics, 200000.0f);
            if (crashing && !released) {
                // What the truck is about to reach stops being held in place.
                physics_api().state(physics, body_state.data());
                const float front = body_state[(lived_first + size_t(lived.car)) * 13 + 2] - lived.bodies[size_t(lived.car)].half[2];
                if (front < lot[1] + 6.6f) {
                    for (size_t i = 1; i < lived.bodies.size(); ++i)
                        if (lived.bodies[i].motion == 1 && std::hypot(lived.bodies[i].pos[0] + 2.0f, lived.bodies[i].pos[2] - 6.0f) < 6.0f)
                            physics_api().release(physics, int(lived_first + i));
                    released = true;
                }
            }
        }
        if (steps) physics_api().state(physics, body_state.data());
        physics_ms = now_ms() - begin;
    }

    Instance instance_of(const Mesh& m, const Mat& world, uint32_t tint) const {
        Instance i{};
        i.world = i.prev = world;
        i.buffer = m.srv;
        i.vertex_at = 0;
        i.index_at = m.info.index_at;
        i.material_at = m.info.material_at;
        i.meshlet_at = m.info.meshlet_at;
        i.meshlet_vertex_at = m.info.meshlet_vertex_at;
        i.meshlet_triangle_at = m.info.meshlet_triangle_at;
        i.meshlet_count = m.info.meshlets;
        std::memcpy(i.bounds, m.info.bounds, sizeof i.bounds);
        i.tint = tint;
        return i;
    }
    void set_instance(uint32_t index, const Mesh& m, const Mat& world, uint32_t tint, bool moving, float extra = 0, bool shown = true,
                      uint32_t mask = 0xff) {
        Instance i = instance_of(m, world, tint);
        if (moving && shadow[index].buffer) i.prev = shadow[index].world;
        i.extra_radius = extra;
        if (!shown) i.meshlet_count = 0;
        shadow[index] = i;
        std::memcpy(instances.ptr + size_t(index) * sizeof(Instance), &i, sizeof i);
        D3D12_RAYTRACING_INSTANCE_DESC d{};
        std::memcpy(d.Transform, world.m, sizeof d.Transform);
        d.InstanceID = index;
        d.InstanceMask = shown ? mask : 0;
        d.AccelerationStructure = m.blas.address;
        std::memcpy(tlas_instances.ptr + size_t(index) * sizeof d, &d, sizeof d);
    }

    // Lamp posts and street furniture from the downloaded models, along the camera's route.
    struct Decor { int model; Mat world; uint32_t mask; };
    std::vector<Decor> decor;
    int model_number(const char* name) const {
        for (size_t i = 0; i < models.size(); ++i)
            if (models[i].name == name) return int(i);
        std::fprintf(stderr, "no model %s\n", name);
        std::exit(1);
    }
    void place_decor() {
        const float length = city.camera.at.back();
        std::vector<std::array<float, 4>> route;
        for (float s = 0; s < length; s += 6) route.push_back(city.camera.sample(s, 0));
        const int lamp = model_number("street_lamp_01");
        for (const Light& l : city.lamps)
            for (const auto& r : route)
                if (std::hypot(l.pos.x - r[0], l.pos.z - r[1]) < 28) {
                    // Lamp posts do not block shadow rays (mask 2), or they would hide their own light.
                    decor.push_back({lamp, place(l.pos.x, 0.05f, l.pos.z, r[2], r[3], l.pos.y / models[size_t(lamp)].height), 0x02});
                    break;
                }
        const char* kinds[] = {"painted_wooden_bench", "metal_trash_can", "potted_plant_02", "fire_hydrant",
                               "potted_plant_02", "concrete_road_barrier", "Barrel_01", "wooden_crate_01"};
        const int car_model = model_number("covered_car");
        int n = 0;
        for (float s = 12; s < length; s += 4.5f, ++n) {
            const float side = n % 2 ? 6.4f : -8.5f;
            const auto at = city.camera.sample(s, side);
            if (n % 11 == 7) // a parked car under a cover, lengthwise along the kerb
                decor.push_back({car_model, place(at[0], 0.08f, at[1], -at[3], at[2]), 0xff});
            else
                decor.push_back({model_number(kinds[n % 8]), place(at[0], 0.1f, at[1], -at[2], -at[3]), 0xff});
        }
    }

    void create_scene() {
        place_decor();
        first_decor = first_prop + uint32_t(city.props.size());
        first_dynamic = first_decor + uint32_t(decor.size());
        instance_count = first_dynamic + uint32_t(city.cars.size() + city.bikes.size() + city.people.size()) + PILES * CRATES + PILES + uint32_t(lived.bodies.size() - 1);
        instance_count += car_slots() - uint32_t(city.cars.size());
        shadow.assign(instance_count, Instance{});
        instances = g.buffer(size_t(instance_count) * sizeof(Instance), Memory::Upload);
        tlas_instances = g.buffer(size_t(instance_count) * sizeof(D3D12_RAYTRACING_INSTANCE_DESC), Memory::Upload);
        for (uint32_t c = 0; c < CHUNKS; ++c) set_instance(c, coarse[c], Mat{}, 0, false);
        set_instance(CHUNKS, surroundings, Mat{}, 0, false);
        for (size_t i = 0; i < decor.size(); ++i)
            set_instance(first_decor + uint32_t(i), model_meshes[size_t(decor[i].model)], decor[i].world, uint32_t(i), false, 0, true, decor[i].mask);
        for (size_t i = 0; i < city.props.size(); ++i) {
            const Prop& p = city.props[i];
            if (p.kind == 5 || p.kind == 6) boats.push_back(uint32_t(i));
            set_instance(first_prop + uint32_t(i), props[p.kind], place(p.x, p.y, p.z, std::cos(p.yaw), std::sin(p.yaw), p.scale),
                         uint32_t(i * 2654435761u >> 16), false);
        }
        auto in = top_inputs();
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO info{};
        g.device->GetRaytracingAccelerationStructurePrebuildInfo(&in, &info);
        tlas = g.buffer(info.ResultDataMaxSizeInBytes, Memory::Device, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        tlas_scratch = g.buffer(info.ScratchDataSizeInBytes, Memory::Device);
        work = g.buffer(8u << 20, Memory::Upload);
        frame_cb = g.buffer(sizeof(Frame), Memory::Upload);
        size_t most_lights = city.lamps.size() + city.cars.size() + VEHICLE_KINDS + 48;
        lights = g.buffer(most_lights * sizeof(Light), Memory::Upload);
        cells = g.buffer(GRID_DIM * GRID_DIM * 8, Memory::Upload);
        cell_lights = g.buffer(most_lights * 36 * 4, Memory::Upload);
        payload = g.buffer(PAYLOAD, Memory::Device);
        payload_staging = g.buffer(PAYLOAD, Memory::Upload);
    }

    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS top_inputs() const {
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS in{};
        in.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL;
        in.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD;
        in.NumDescs = instance_count;
        in.InstanceDescs = tlas_instances.address;
        return in;
    }

    // w x h is what gets rendered; ow x oh is the finished picture, the same unless upscaling.
    void resize(uint32_t w, uint32_t h, uint32_t ow = 0, uint32_t oh = 0) {
        width = w;
        height = h;
        out_width = ow ? ow : w;
        out_height = oh ? oh : h;
        const uint64_t on = uint64_t(out_width) * out_height;
        D3D12_HEAP_PROPERTIES heap_props{D3D12_HEAP_TYPE_DEFAULT};
        D3D12_RESOURCE_DESC rd{D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, w, h, 1, 1, DXGI_FORMAT_R32G32_UINT, {1, 0},
                               D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET};
        D3D12_CLEAR_VALUE clear{DXGI_FORMAT_R32G32_UINT};
        CHECK(g.device->CreateCommittedResource(&heap_props, D3D12_HEAP_FLAG_NONE, &rd, D3D12_RESOURCE_STATE_RENDER_TARGET, &clear,
                                                IID_PPV_ARGS(visibility.ReleaseAndGetAddressOf())));
        g.device->CreateRenderTargetView(visibility.Get(), nullptr, rtv_heap->GetCPUDescriptorHandleForHeapStart());
        D3D12_SHADER_RESOURCE_VIEW_DESC sv{DXGI_FORMAT_R32G32_UINT, D3D12_SRV_DIMENSION_TEXTURE2D, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
        sv.Texture2D.MipLevels = 1;
        g.device->CreateShaderResourceView(visibility.Get(), &sv, g.cpu_slot(0));
        rd.Format = DXGI_FORMAT_R32_TYPELESS;
        rd.Flags = D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        clear = {DXGI_FORMAT_D32_FLOAT};
        CHECK(g.device->CreateCommittedResource(&heap_props, D3D12_HEAP_FLAG_NONE, &rd, D3D12_RESOURCE_STATE_DEPTH_WRITE, &clear,
                                                IID_PPV_ARGS(depth.ReleaseAndGetAddressOf())));
        D3D12_DEPTH_STENCIL_VIEW_DESC dv{DXGI_FORMAT_D32_FLOAT, D3D12_DSV_DIMENSION_TEXTURE2D};
        g.device->CreateDepthStencilView(depth.Get(), &dv, dsv_heap->GetCPUDescriptorHandleForHeapStart());
        sv.Format = DXGI_FORMAT_R32_FLOAT;
        g.device->CreateShaderResourceView(depth.Get(), &sv, g.cpu_slot(1));
        uint32_t levels = 0, offset = 0, lw = w, lh = h;
        while (levels < 14 && (lw > 1 || lh > 1)) {
            lw = (lw + 1) / 2;
            lh = (lh + 1) / 2;
            frame.hiz[levels][0] = offset;
            frame.hiz[levels][1] = lw;
            frame.hiz[levels][2] = lh;
            offset += lw * lh;
            ++levels;
        }
        frame.hiz_levels = levels;
        hiz = g.buffer(offset * 4ull, Memory::Device);
        uint64_t bloom_pixels = 0;
        for (uint32_t l = 1; l <= 5; ++l) bloom_pixels += uint64_t(std::max(w >> l, 1u)) * std::max(h >> l, 1u);
        bloom = g.buffer(bloom_pixels * 16, Memory::Device);
        D3D12_UNORDERED_ACCESS_VIEW_DESC bv{DXGI_FORMAT_UNKNOWN, D3D12_UAV_DIMENSION_BUFFER};
        bv.Buffer = {0, UINT(bloom_pixels), 16, 0, D3D12_BUFFER_UAV_FLAG_NONE};
        g.device->CreateUnorderedAccessView(bloom.res.Get(), nullptr, &bv, g.cpu_slot(8));
        uint64_t n = uint64_t(w) * h;
        for (auto& s : surfaces) s = g.buffer(n * 48, Memory::Device);
        noisy = g.buffer(n * 16, Memory::Device);
        for (auto& s : history) s = g.buffer(n * 16, Memory::Device);
        filter_a = g.buffer(n * 16, Memory::Device);
        filter_b = g.buffer(n * 16, Memory::Device);
        output = g.buffer(on * 4, Memory::Device);
        guide = g.buffer(n * 16, Memory::Device);
        sharp = g.buffer(n * 16, Memory::Device);
        guide_half = g.buffer(n * 16, Memory::Device);
        shadow_raw = g.buffer(n * 16, Memory::Device);
        for (auto& s : shadow_history) s = g.buffer(n * 16, Memory::Device);
        shadow_out = g.buffer(n * 16, Memory::Device);
        hdr = g.buffer(n * 16, Memory::Device);
        for (auto& s : taa_history) s = g.buffer(on * 16, Memory::Device);
        readback = g.buffer(on * 4, Memory::Readback);
        frame_index = 0;
    }

    // ---- Traffic: cars brake and queue, so they do not drive through each other ----
    // What traffic stops for, other than traffic.
    std::vector<Obstacle> obstacles() const {
        std::vector<Obstacle> all;
        for (const Route& r : city.bikes) {
            auto p = r.sample(r.offset + r.speed * sim_time, 0.5f);
            all.push_back({p[0], p[1], p[2], p[3], 0.9f, 0.35f, -1});
        }
        for (size_t i = 0; i < city.people.size(); ++i) {
            const Route& r = city.people[i];
            auto p = r.sample(r.offset + r.speed * sim_time, 0.6f + 0.12f * float(i % 5));
            all.push_back({p[0], p[1], p[2], p[3], 0.3f, 0.3f, -1});
        }
        for (int b = 1; b < BODIES; ++b) {
            const float* s = &body_state[size_t(b) * 13];
            float half = b > PILES * CRATES ? 0.8f : 0.35f;
            all.push_back({s[0], s[2], 1, 0, half, half, LOOSE_THING});
        }
        return all;
    }

    void drive(float dt) {
        if (traffic.empty()) {
            traffic.resize(city.cars.size());
            for (size_t i = 0; i < traffic.size(); ++i) traffic[i].s = city.cars[i].offset;
        }
        kinematic_grid.clear();
        for (size_t i = 0; i < traffic.size(); ++i) {
            traffic[i].pose = city.cars[i].sample(traffic[i].s);
            if (!traffic[i].hidden) kinematic_grid.add(car_box(traffic[i].pose, int(i)));
        }
        for (const Obstacle& o : obstacles()) kinematic_grid.add(o);
        for (size_t i = 0; i < traffic.size(); ++i) {
            Car& car_i = traffic[i];
            Obstacle me = car_box(car_i.pose, int(i));
            bool blocked = false, inside = false;
            kinematic_grid.around(me, [&](const Obstacle& o) {
                if (o.car == int(i)) return false;
                if (o.car >= 0 && o.car < int(i) && overlaps(me, o)) inside = true;
                // Two cars facing each other's path: the lower number goes first.
                if (in_front(me, o) && !(o.car > int(i) && in_front(o, me))) blocked = true;
                return false;
            });
            // Should two still end up in the same place, draw only one: no flicker.
            car_i.hidden = inside;
            if (blocked && !inside) {
                car_i.waited += dt;
                if (car_i.waited > 12.0f) { car_i.s += 14.0f; car_i.waited = 0; } // break a gridlock
            } else {
                car_i.s += city.cars[i].speed * dt;
                car_i.waited = 0;
            }
            car_i.pose = city.cars[i].sample(car_i.s);
        }
    }

    // ---- Vehicles from the module ----

    // Instance slots: every traffic car with its wheels, then one of each kind for you.
    uint32_t car_slots() const {
        if (!module_traffic) return uint32_t(city.cars.size());
        uint32_t n = uint32_t(city.cars.size()) * 5;
        for (int w : WHEEL_COUNT) n += 1 + uint32_t(w);
        return n;
    }
    // How far the drawn moment is between the last two physics steps.
    float step_alpha() const { return std::clamp(physics_clock * 60.0f, 0.0f, 1.0f); }

    void draw_vehicle(uint32_t& at, int kind, int vehicle, uint32_t tint, bool moving, bool lit) {
        VhState s{};
        VhWheel wheels[18]{};
        if (vehicle >= 0) {
            vh_state(fleet.host, vehicle, step_alpha(), &s);
            vh_wheels(fleet.host, vehicle, step_alpha(), wheels, WHEEL_COUNT[kind]);
        }
        Mat body = vehicle >= 0 ? from_quat(s.position, s.rotation) : Mat{};
        if (kind == CAR_KIND) { // the car mesh faces +x and stands on the ground
            Mat fit;
            fit.m[0][0] = 0; fit.m[0][2] = -1; fit.m[2][0] = 1; fit.m[2][2] = 0; fit.m[1][3] = -0.52f;
            body = body * fit;
        }
        set_instance(at++, vehicle_bodies[kind], body, tint, moving, 0, vehicle >= 0);
        for (int w = 0; w < WHEEL_COUNT[kind]; ++w)
            set_instance(at++, vehicle_wheels[kind], vehicle >= 0 ? from_quat(wheels[w].position, wheels[w].rotation) : Mat{}, 0, moving, 0, vehicle >= 0);
        if (lit && vehicle >= 0) {
            const Float3 f = vehicle_forward(s.rotation);
            all_lights.push_back({{s.position[0] + f.x * 3.2f, 0.8f, s.position[2] + f.z * 3.2f}, 20.0f, {12, 11.5f, 10}, 0});
        }
    }

    // Static boxes where the buildings' outer walls are, from the coarse city geometry. Where a
    // traffic lane runs through a building (an arch, or the map's error) there is no wall.
    void collect_walls() {
        std::map<std::pair<int, int>, std::vector<std::array<float, 2>>> lanes; // points per 4 m cell
        auto cell = [](float v) { return int(std::floor(v / 4)); };
        for (const Route& r : city.cars)
            for (float s = 0; s < 2 * r.at.back(); s += 1) {
                const auto p = r.sample(s);
                lanes[{cell(p[0]), cell(p[1])}].push_back({p[0], p[1]});
            }
        auto crosses_a_lane = [&](float ax, float az, float bx, float bz) {
            const float length = std::hypot(bx - ax, bz - az);
            for (float on = 0; on <= length; on += 0.5f) {
                const float x = ax + (bx - ax) * on / length, z = az + (bz - az) * on / length;
                for (int i = cell(x - 1.2f); i <= cell(x + 1.2f); ++i)
                    for (int k = cell(z - 1.2f); k <= cell(z + 1.2f); ++k)
                        if (auto found = lanes.find({i, k}); found != lanes.end())
                            for (const auto& p : found->second)
                                if (std::hypot(p[0] - x, p[1] - z) < 1.2f) return true;
            }
            return false;
        };
        void* scratch = VirtualAlloc(nullptr, 64 << 20, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        std::map<std::array<int, 4>, bool> seen;
        for (int c = 0; c < CHUNKS; ++c) {
            const ChunkEntry& e = city.chunks[c];
            const uint32_t nv = e.coarse_vertices, nt = e.coarse_triangles;
            if (!nt) continue;
            loader.read(e.coarse_offset, scratch, align_up(nv * sizeof(Vertex) + nt * 16ull, 4096));
            auto* base = static_cast<const std::byte*>(scratch);
            auto* v = reinterpret_cast<const Vertex*>(base);
            auto* indices = reinterpret_cast<const uint32_t*>(base + nv * sizeof(Vertex));
            for (uint32_t i = 0; i < nt; ++i)
                for (int k = 0; k < 3; ++k) { // an upright triangle standing on a level edge
                    const Vertex &a = v[indices[i * 3 + k]], &b = v[indices[i * 3 + (k + 1) % 3]], &top = v[indices[i * 3 + (k + 2) % 3]];
                    const float dx = b.x - a.x, dz = b.z - a.z, length = std::hypot(dx, dz), height = top.y - a.y;
                    if (std::fabs(a.y - b.y) > 0.01f || a.y > 1.5f || length < 0.6f || height < 1.2f) continue;
                    if (std::min(std::hypot(top.x - a.x, top.z - a.z), std::hypot(top.x - b.x, top.z - b.z)) > 0.05f) continue;
                    std::array<int, 4> key{int(a.x * 10), int(a.z * 10), int(b.x * 10), int(b.z * 10)};
                    if (std::tie(key[2], key[3]) < std::tie(key[0], key[1])) key = {key[2], key[3], key[0], key[1]};
                    if (!seen.emplace(key, true).second) continue;
                    if (crosses_a_lane(a.x, a.z, b.x, b.z)) { ++walls_open; continue; }
                    const float turn = std::atan2(-dz, dx) / 2;
                    walls.push_back({{length / 2, height / 2, 0.1f}, {(a.x + b.x) / 2, a.y + height / 2, (a.z + b.z) / 2}, {0, std::sin(turn), 0, std::cos(turn)}});
                }
        }
        VirtualFree(scratch, 0, MEM_RELEASE);
    }

    void create_fleet() {
        std::vector<float> starts;
        for (const Car& c : traffic) starts.push_back(c.s);
        fleet.create(valk_newest_scene(), walls, city.cars, starts);
        fleet.think(1.0f / 60.0f, city.cars, obstacles()); // every car gets its vehicle now, not mid-frame
    }
    void sync() {
        if (physics_thread.joinable()) physics_thread.join();
    }
    // Behind your vehicle, turning with it; the mouse and arrows look around.
    bool chase(Camera& camera, float orbit_yaw, float orbit_pitch) const {
        VhState s;
        if (!fleet.host || !fleet.mine_state(step_alpha(), s)) return false;
        const Float3 f = normalize(vehicle_forward(s.rotation));
        const float yaw = std::atan2(f.z, f.x) + orbit_yaw;
        const float back[VEHICLE_KINDS] = {9, 6, 14}, up[VEHICLE_KINDS] = {2.8f, 2.2f, 5.0f};
        camera = {{s.position[0] - std::cos(yaw) * back[fleet.kind], std::max(s.position[1] + up[fleet.kind], 0.6f),
                   s.position[2] - std::sin(yaw) * back[fleet.kind]}, yaw, -0.2f + orbit_pitch};
        return true;
    }

    // Everything that moves, the lights and the list of things to draw.
    void update(const Camera& camera, float dt, int when) {
        sim_time += dt;
        const float t = sim_time;
        all_lights.clear();
        if (when < 2) all_lights = city.lamps;
        uint32_t car_at = first_dynamic, at = first_dynamic + car_slots();
        // Boats rise, fall and roll a little.
        for (uint32_t b : boats) {
            const Prop& p = city.props[b];
            float phase = t * 1.3f + float(b % 97), roll = 0.03f * std::sin(phase * 0.8f);
            Mat world = place(p.x, p.y + 0.07f * std::sin(phase), p.z, std::cos(p.yaw), std::sin(p.yaw), p.scale);
            Mat tilt;
            tilt.m[1][1] = std::cos(roll); tilt.m[1][2] = -std::sin(roll); tilt.m[2][1] = std::sin(roll); tilt.m[2][2] = std::cos(roll);
            set_instance(first_prop + b, props[p.kind], world * tilt, b * 2654435761u >> 16, dt > 0);
        }
        for (size_t i = 0; i < city.bikes.size(); ++i, ++at) {
            const Route& r = city.bikes[i];
            auto s = r.sample(r.offset + r.speed * t, 0.5f);
            set_instance(at, cyclist, place(s[0], 0.08f, s[1], s[2], s[3]), uint32_t(i * 7 + 3), dt > 0);
        }
        auto* bone = reinterpret_cast<Mat*>(bones.ptr);
        for (size_t i = 0; i < city.people.size(); ++i, ++at) {
            const Route& r = city.people[i];
            float walked = r.offset + r.speed * t;
            auto s = r.sample(walked, 0.6f + 0.12f * float(i % 5));
            float phase = walked / 1.4f * 6.2831853f + float(i);
            Mat world = place(s[0], 0.1f, s[1], s[2], s[3], 0.92f + 0.02f * float(i % 9));
            if (int(i) < skinned_count) {
                pose(std::fmod(phase, 6.2831853f), bone + i * 7);
                set_instance(at, skinned[i], world, uint32_t(i * 13), dt > 0, 0.5f);
            } else {
                int p = int(std::fmod(phase, 6.2831853f) / 6.2831853f * POSES) % POSES;
                set_instance(at, poses[p], world, uint32_t(i * 13), dt > 0);
            }
        }
        if (physics_thread.joinable()) physics_thread.join(); // the step started last frame
        if (module_traffic && fleet.host) {
            if (dt > 0) fleet.think(dt, city.cars, obstacles());
            for (size_t i = 0; i < fleet.drivers.size(); ++i)
                draw_vehicle(car_at, CAR_KIND, fleet.drivers[i].vehicle, uint32_t(i), dt > 0, when < 2);
            for (int k = 0; k < VEHICLE_KINDS; ++k)
                draw_vehicle(car_at, k, fleet.mine[k], 1u + uint32_t(k), dt > 0, when < 2);
        } else {
            if (dt > 0 || traffic.empty()) drive(dt);
            for (size_t i = 0; i < city.cars.size(); ++i, ++car_at) {
                const auto& s = traffic[i].pose;
                set_instance(car_at, car, place(s[0], 0.06f, s[1], s[2], s[3]), uint32_t(i), dt > 0, 0, !traffic[i].hidden);
                if (when < 2 && !traffic[i].hidden)
                    all_lights.push_back({{s[0] + s[2] * 3.2f, 0.8f, s[1] + s[3] * 3.2f}, 20.0f, {12, 11.5f, 10}, 0});
            }
        }
        for (int b = 1; b < BODIES; ++b, ++at) {
            const float* s = &body_state[size_t(b) * 13];
            const bool is_ball = b > PILES * CRATES;
            set_instance(at, is_ball ? wrecker : crate, from_quat(s, s + 3), uint32_t(b), dt > 0);
        }
        for (size_t i = 1; i < lived.bodies.size(); ++i, ++at) {
            const float* s = &body_state[(lived_first + i) * 13];
            set_instance(at, lived_meshes[size_t(lived_mesh[i])], from_quat(s, s + 3), lived_tint[i], dt > 0);
        }
        if (when < 2) // a ceiling lamp in every room and two in each corridor
            for (int storey = 0; storey < 4; ++storey) {
                const float y = 3.2f * float(storey) + 2.6f;
                for (int i = 0; i < 4; ++i)
                    for (float z : {-4.0f, 4.0f}) all_lights.push_back({{lot[0] - 6.0f + 4 * i, y, lot[1] + z}, 5.0f, {3.2f, 2.5f, 1.7f}, 0});
                for (float x : {-4.0f, 4.0f}) all_lights.push_back({{lot[0] + x, y, lot[1]}, 5.0f, {2.4f, 2.4f, 2.6f}, 0});
            }
        if (dt > 0) physics_thread = std::thread([this, dt] { step_physics(dt); });
        if (dt > 0 && game_work) game_work->kick();

        build_light_grid();
        stream(camera);
    }

    void build_light_grid() {
        if (!all_lights.empty()) std::memcpy(lights.ptr, all_lights.data(), all_lights.size() * sizeof(Light));
        grid_counts.assign(GRID_DIM * GRID_DIM, 0);
        auto for_cells = [&](const Light& l, auto&& fn) {
            auto cell = [](float v) { return std::clamp(int((v - GRID_MIN) / GRID_CELL), 0, int(GRID_DIM) - 1); };
            for (int z = cell(l.pos.z - l.radius); z <= cell(l.pos.z + l.radius); ++z)
                for (int x = cell(l.pos.x - l.radius); x <= cell(l.pos.x + l.radius); ++x) {
                    float x0 = GRID_MIN + float(x) * GRID_CELL, z0 = GRID_MIN + float(z) * GRID_CELL;
                    float dx = l.pos.x - std::clamp(l.pos.x, x0, x0 + GRID_CELL), dz = l.pos.z - std::clamp(l.pos.z, z0, z0 + GRID_CELL);
                    if (dx * dx + dz * dz < l.radius * l.radius) fn(uint32_t(z) * GRID_DIM + uint32_t(x));
                }
        };
        for (const auto& l : all_lights) for_cells(l, [&](uint32_t c) { ++grid_counts[c]; });
        grid_offsets.assign(GRID_DIM * GRID_DIM, 0);
        uint32_t total = 0;
        auto* cell_out = reinterpret_cast<uint32_t*>(cells.ptr);
        for (size_t c = 0; c < grid_counts.size(); ++c) {
            grid_offsets[c] = total;
            cell_out[c * 2] = total;
            cell_out[c * 2 + 1] = grid_counts[c];
            total += grid_counts[c];
        }
        grid_items.resize(total);
        for (uint32_t i = 0; i < all_lights.size(); ++i) for_cells(all_lights[i], [&](uint32_t c) { grid_items[grid_offsets[c]++] = i; });
        if (total * 4ull > cell_lights.res->GetDesc().Width) { std::fprintf(stderr, "light grid overflow\n"); std::exit(1); }
        if (total) std::memcpy(cell_lights.ptr, grid_items.data(), total * 4ull);
    }

    static float chunk_distance(int c, float x, float z) {
        float x0 = -1024.0f + float(c % 16) * 128.0f, z0 = -1024.0f + float(c / 16) * 128.0f;
        float dx = x - std::clamp(x, x0, x0 + 128.0f), dz = z - std::clamp(z, z0, z0 + 128.0f);
        return std::sqrt(dx * dx + dz * dz);
    }
    void stream(const Camera& camera) {
        std::vector<std::pair<float, int>> wanted;
        for (int c = 0; c < CHUNKS; ++c) {
            float d = chunk_distance(c, camera.eye.x, camera.eye.z);
            Chunk& k = chunks[c];
            if (k.state == 2 && d > UNLOAD) {
                set_instance(uint32_t(c), coarse[c], Mat{}, 0, false);
                g.free_slots.push_back(k.mesh.srv);
                k.mesh = {};
                k.state = 0;
            } else if (k.state == 0 && d < LOAD) {
                wanted.push_back({d, c});
            }
        }
        std::sort(wanted.begin(), wanted.end());
        std::lock_guard hold(loader.lock);
        size_t queued = loader.requests.size();
        for (auto& [d, c] : wanted) {
            if (queued >= 4) break;
            chunks[c].state = 1;
            loader.requests.push_back(c);
            ++queued;
        }
        loader.wake.notify_all();
    }

    // Which meshlets to hand to the rasteriser: a coarse per-object frustum test here,
    // the fine tests (frustum and occlusion per meshlet) on the GPU.
    uint32_t build_work() {
        auto* out = reinterpret_cast<uint32_t*>(work.ptr);
        const uint32_t capacity = uint32_t(work.res->GetDesc().Width / 8);
        uint32_t n = 0;
        for (uint32_t i = 0; i < instance_count; ++i) {
            const Instance& o = shadow[i];
            if (!o.meshlet_count) continue;
            const Mat& m = o.world;
            const float* b = o.bounds;
            Float3 c{m.m[0][0] * b[0] + m.m[0][1] * b[1] + m.m[0][2] * b[2] + m.m[0][3], m.m[1][0] * b[0] + m.m[1][1] * b[1] + m.m[1][2] * b[2] + m.m[1][3],
                     m.m[2][0] * b[0] + m.m[2][1] * b[1] + m.m[2][2] * b[2] + m.m[2][3]};
            float r = b[3] * 1.3f + o.extra_radius;
            if (i >= first_prop) {
                float dx = c.x - frame.eye[0], dz = c.z - frame.eye[2];
                if (dx * dx + dz * dz > DRAW_PROPS * DRAW_PROPS) continue;
                // The models are dense and have no coarser versions: draw them near the camera only.
                if (i >= first_decor && i < first_dynamic && dx * dx + dz * dz > 170.0f * 170.0f) continue;
            }
            bool inside = true;
            for (auto& p : frame.planes)
                if (p[0] * c.x + p[1] * c.y + p[2] * c.z + p[3] < -r) { inside = false; break; }
            if (!inside) continue;
            for (uint32_t k = 0; k < o.meshlet_count && n < capacity; ++k, ++n) {
                out[n * 2] = i;
                out[n * 2 + 1] = k;
            }
        }
        return n;
    }

    static Float3 light_direction(int when) {
        return when == 0 ? normalize({-0.80f, 0.36f, -0.28f}) : when == 1 ? normalize({-0.97f, 0.13f, -0.16f}) : normalize({-0.45f, 0.82f, 0.35f});
    }
    void set_frame(const Camera& camera, int when) {
        auto halton = [](uint32_t i, uint32_t base) {
            float f = 1, r = 0;
            for (; i; i /= base) { f /= float(base); r += f * float(i % base); }
            return r;
        };
        const float ratio = float(out_width) / float(width);
        const uint32_t phases = uint32_t(std::ceil(8 * ratio * ratio));
        float jx = halton(frame_index % phases + 1, 2) - 0.5f, jy = halton(frame_index % phases + 1, 3) - 0.5f;
        frame.jitter[2] = frame_index ? frame.jitter[0] : jx;
        frame.jitter[3] = frame_index ? frame.jitter[1] : jy;
        frame.jitter[0] = jx;
        frame.jitter[1] = jy;
        Float3 fw{std::cos(camera.yaw) * std::cos(camera.pitch), std::sin(camera.pitch), std::sin(camera.yaw) * std::cos(camera.pitch)};
        Float3 r = normalize(cross(fw, {0, 1, 0})), u = cross(r, fw);
        float tx = 0.75f, ty = 0.75f * float(height) / float(width);
        std::memcpy(frame.prev_eye, frame.eye, 64);
        auto put = [](float* to, Float3 v) { to[0] = v.x; to[1] = v.y; to[2] = v.z; to[3] = 0; };
        put(frame.eye, camera.eye);
        put(frame.right, r * tx);
        put(frame.up, u * ty);
        put(frame.forward, fw);
        if (frame_index == 0) std::memcpy(frame.prev_eye, frame.eye, 64);
        Float3 normals[5] = {fw, normalize(r + fw * tx), normalize(fw * tx - r), normalize(u + fw * ty), normalize(fw * ty - u)};
        for (int i = 0; i < 5; ++i) {
            put(frame.planes[i], normals[i]);
            frame.planes[i][3] = -dot(normals[i], camera.eye);
        }
        // 0 night (moon), 1 sunset, 2 midday
        // The moon at night and the evening sun both stand over the sea, to the west.
        const Float3 dirs[3] = {light_direction(0), light_direction(1), light_direction(2)};
        const Float3 colors[3] = {{0.012f, 0.016f, 0.03f}, {2.4f, 1.15f, 0.42f}, {3.1f, 2.9f, 2.55f}};
        put(frame.sun_dir, dirs[when]);
        frame.sun_dir[3] = float(when);
        put(frame.sun_color, colors[when]);
        if (exposure_when != when) exposure = when == 0 ? 4.5f : when == 1 ? 0.85f : 0.62f; // until the first frame is measured
        frame.exposure = exposure;
        frame.width = width;
        frame.height = height;
        frame.out_size[0] = out_width;
        frame.out_size[1] = out_height;
        frame.frame_index = frame_index;
        frame.flags = frame_index > 0 ? 2u : 0u;
        frame.grid_min = GRID_MIN;
        frame.grid_cell = GRID_CELL;
        frame.grid_dim = GRID_DIM;
        frame.time = sim_time;
        frame.near_plane = 0.1f;
    }

    void bind(bool graphics) const {
        auto* c = g.cmd.Get();
        ID3D12DescriptorHeap* heaps[] = {g.heap.Get()};
        c->SetDescriptorHeaps(1, heaps);
        const D3D12_GPU_VIRTUAL_ADDRESS srv[] = {tlas.address, instances.address, work.address, lights.address, cells.address, cell_lights.address, bones.address};
        const D3D12_GPU_VIRTUAL_ADDRESS uav[] = {surfaces[swap].address, surfaces[1 - swap].address, noisy.address, history[swap].address,
                                                 history[1 - swap].address, filter_a.address, filter_b.address, output.address, guide.address,
                                                 sharp.address, guide_half.address, hiz.address, shadow_raw.address,
                                                 shadow_history[swap].address, shadow_history[1 - swap].address, shadow_out.address, hdr.address,
                                                 taa_history[swap].address, taa_history[1 - swap].address};
        if (graphics) {
            c->SetGraphicsRootSignature(root.Get());
            c->SetGraphicsRootConstantBufferView(0, frame_cb.address);
            for (UINT i = 0; i < 7; ++i) c->SetGraphicsRootShaderResourceView(2 + i, srv[i]);
            for (UINT i = 0; i < 19; ++i) c->SetGraphicsRootUnorderedAccessView(9 + i, uav[i]);
        } else {
            c->SetComputeRootSignature(root.Get());
            c->SetComputeRootConstantBufferView(0, frame_cb.address);
            for (UINT i = 0; i < 7; ++i) c->SetComputeRootShaderResourceView(2 + i, srv[i]);
            for (UINT i = 0; i < 19; ++i) c->SetComputeRootUnorderedAccessView(9 + i, uav[i]);
        }
    }
    void constants(uint32_t a, uint32_t b = 0, uint32_t c = 0, uint32_t d = 0) const {
        const uint32_t v[4] = {a, b, c, d};
        g.cmd->SetComputeRoot32BitConstants(1, 4, v, 0);
    }
    void pass(const char* name, uint32_t w, uint32_t h, uint32_t a = 0) const {
        g.cmd->SetPipelineState(pipelines.at(name).Get());
        constants(a);
        g.cmd->Dispatch((w + 7) / 8, (h + 7) / 8, 1);
        g.barrier();
    }

    FrameTimes render(const Camera& camera, float dt, int when) {
        const double begin = now_ms();
        set_frame(camera, when);
        update(camera, dt, when);
        // At most one chunk per frame goes to the GPU.
        std::unique_ptr<Pending> arriving;
        int arriving_chunk = -1;
        {
            std::pair<int, Packed> item{-1, {}};
            {
                std::lock_guard hold(loader.lock);
                if (!loader.done.empty()) {
                    item = std::move(loader.done.front());
                    loader.done.pop_front();
                }
            }
            if (item.first >= 0) {
                arriving_chunk = item.first;
                arriving = std::make_unique<Pending>(prepare(g, std::move(item.second), STATIC_FLAGS));
                arriving->mesh.srv = g.take_slot();
                g.raw_srv(arriving->mesh.srv, arriving->mesh.data, arriving->mesh.bytes);
                chunks[arriving_chunk].mesh = arriving->mesh;
                chunks[arriving_chunk].state = 2;
                set_instance(uint32_t(arriving_chunk), chunks[arriving_chunk].mesh, Mat{}, 0, false);
            }
        }
        std::memcpy(frame_cb.ptr, &frame, sizeof frame);
        stream_textures();
        const uint32_t drawn = build_work();
        const double cpu_done = now_ms();

        g.submit([&] {
            auto* c = g.cmd.Get();
            UINT stamp = 0;
            auto mark = [&] { c->EndQuery(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, stamp++); };
            bind(false);
            mark();
            const uint32_t words = 4 + uint32_t(surfaces_table.size());
            c->SetPipelineState(pipelines.at("frameStart").Get());
            constants(words);
            c->Dispatch((words + 63) / 64, 1, 1);
            g.barrier();
            // 1. Pose the skinned people and refit their ray tracing structures.
            const int posed_now = std::min<int>(skinned_count, int(city.people.size()));
            if (posed_now > 0) {
                std::vector<D3D12_RESOURCE_BARRIER> writable;
                for (int i = 0; i < posed_now; ++i)
                    writable.push_back(Gpu::transition(skinned[i].data.res.Get(), D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                                                       D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
                c->ResourceBarrier(UINT(writable.size()), writable.data());
                c->SetPipelineState(pipelines.at("skin").Get());
                for (int i = 0; i < posed_now; ++i) {
                    constants(person_rest_srv, skinned_uav[i], skinned[i].info.vertices, uint32_t(i * 7));
                    c->Dispatch((skinned[i].info.vertices + 63) / 64, 1, 1);
                }
                std::vector<D3D12_RESOURCE_BARRIER> ready;
                for (int i = 0; i < posed_now; ++i)
                    ready.push_back(Gpu::transition(skinned[i].data.res.Get(), D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                                                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE));
                c->ResourceBarrier(UINT(ready.size()), ready.data());
                for (int i = 0; i < posed_now; ++i) {
                    auto geo = geometry_of(skinned[i]);
                    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC d{};
                    d.Inputs = bottom_inputs(&geo, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(
                                                       SKINNED_FLAGS | D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PERFORM_UPDATE));
                    d.SourceAccelerationStructureData = d.DestAccelerationStructureData = skinned[i].blas.address;
                    d.ScratchAccelerationStructureData = skin_scratch.address + uint64_t(i) * skin_scratch_step;
                    c->BuildRaytracingAccelerationStructure(&d, 0, nullptr);
                }
                g.barrier();
            }
            mark();
            // 2. A newly streamed chunk.
            if (arriving) {
                c->CopyBufferRegion(payload.res.Get(), 0, payload_staging.res.Get(), 0, PAYLOAD);
                record_copy_and_build(g, *arriving, STATIC_FLAGS);
            }
            mark();
            // 3. The top level structure over everything.
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC top{};
            top.Inputs = top_inputs();
            top.DestAccelerationStructureData = tlas.address;
            top.ScratchAccelerationStructureData = tlas_scratch.address;
            c->BuildRaytracingAccelerationStructure(&top, 0, nullptr);
            g.barrier();
            mark();
            // 4. Visibility.
            auto rtv = rtv_heap->GetCPUDescriptorHandleForHeapStart();
            auto dsv = dsv_heap->GetCPUDescriptorHandleForHeapStart();
            const float none[4] = {0, 0, 0, 0};
            c->ClearRenderTargetView(rtv, none, 0, nullptr);
            c->ClearDepthStencilView(dsv, D3D12_CLEAR_FLAG_DEPTH, 0.0f, 0, 0, nullptr);
            c->OMSetRenderTargets(1, &rtv, FALSE, &dsv);
            D3D12_VIEWPORT vp{0, 0, float(width), float(height), 0, 1};
            D3D12_RECT sc{0, 0, LONG(width), LONG(height)};
            c->RSSetViewports(1, &vp);
            c->RSSetScissorRects(1, &sc);
            bind(true);
            c->SetPipelineState(raster.Get());
            const uint32_t v[4] = {drawn, 0, 0, 0};
            c->SetGraphicsRoot32BitConstants(1, 4, v, 0);
            for (uint32_t first = 0; first < drawn; first += 32u * 65535u) c->DispatchMesh((std::min(drawn - first, 32u * 65535u) + 31) / 32, 1, 1);
            mark();
            // 5. Surfaces from visibility, then the depth pyramid for next frame.
            D3D12_RESOURCE_BARRIER read[2] = {
                Gpu::transition(visibility.Get(), D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
                Gpu::transition(depth.Get(), D3D12_RESOURCE_STATE_DEPTH_WRITE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)};
            c->ResourceBarrier(2, read);
            bind(false);
            pass("resolve", width, height);
            c->SetPipelineState(pipelines.at("reduce").Get());
            for (uint32_t level = 0; level < frame.hiz_levels; ++level) {
                constants(level);
                c->Dispatch((frame.hiz[level][1] + 7) / 8, (frame.hiz[level][2] + 7) / 8, 1);
                g.barrier();
            }
            for (auto& b : read) std::swap(b.Transition.StateBefore, b.Transition.StateAfter);
            c->ResourceBarrier(2, read);
            mark();
            // 6. The sky dome: one row in eight per frame, all of it when the time of day changes.
            {
                auto open = Gpu::transition(dome.Get(), D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                c->ResourceBarrier(1, &open);
                c->SetPipelineState(pipelines.at("skyUpdate").Get());
                const bool all = sky_when != when;
                for (uint32_t phase = 0; phase < (all ? 8u : 1u); ++phase) {
                    constants(all ? phase : frame_index % 8);
                    c->Dispatch(SKY_WIDTH / 8, SKY_HEIGHT / 64, 1);
                }
                sky_when = when;
                std::swap(open.Transition.StateBefore, open.Transition.StateAfter);
                c->ResourceBarrier(1, &open);
            }
            mark();
            // 7. Lighting.
            pass("direct", width, height);
            mark();
            pass("shadowTemporal", width, height);
            pass("shadowFilter", width, height);
            mark();
            pass("bounceHalf", width / 2, height / 2);
            mark();
            pass("temporalHalf", width / 2, height / 2);
            pass("atrousHalf", width / 2, height / 2, 1);
            pass("atrousHalf", width / 2, height / 2, 2 | 0x100);
            pass("atrousHalf", width / 2, height / 2, 4);
            mark();
            pass("composite", width, height);
            mark();
            pass("meter", width / 16, height / 16);
            for (uint32_t level = 1; level <= 5; ++level) pass("bloomDown", std::max(width >> level, 1u), std::max(height >> level, 1u), level);
            for (uint32_t level = 4; level >= 1; --level) pass("bloomUp", std::max(width >> level, 1u), std::max(height >> level, 1u), level);
            mark();
            pass("taa", out_width, out_height);
            mark();
            auto done = Gpu::transition(stats.res.Get(), D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
            c->ResourceBarrier(1, &done);
            c->CopyBufferRegion(stats_readback.res.Get(), 0, stats.res.Get(), 0, 16 + surfaces_table.size() * 4);
            c->ResolveQueryData(g.queries.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0, TIMESTAMPS, g.query_readback.res.Get(), 0);
        });

        read_stats(dt, when);

        FrameTimes out{};
        out.cpu_ms = cpu_done - begin;
        out.physics_ms = physics_ms;
        out.meshlets = drawn;
        out.built_chunks = arriving ? 1 : 0;
        out.instances = instance_count;
        uint64_t stamps[TIMESTAMPS];
        std::memcpy(stamps, g.query_readback.ptr, sizeof stamps);
        for (int i = 0; i < TIMESTAMPS - 1; ++i) out.stage[i] = double(stamps[i + 1] - stamps[i]) / g.frequency * 1e3;
        out.gpu_ms = double(stamps[TIMESTAMPS - 1] - stamps[0]) / g.frequency * 1e3;
        swap ^= 1;
        ++frame_index;
        return out;
    }

    void save(const std::string& path) const {
        g.submit([&] { g.cmd->CopyBufferRegion(readback.res.Get(), 0, output.res.Get(), 0, uint64_t(out_width) * out_height * 4); });
        std::ofstream out(path, std::ios::binary);
        out << "P6\n" << out_width << " " << out_height << "\n255\n";
        for (size_t i = 0; i < size_t(out_width) * out_height; ++i) out.write(reinterpret_cast<const char*>(readback.ptr + i * 4), 3);
    }

    // Fixed viewpoints for the sea side: beach, marina, the city from the water, and the sky.
    Camera viewpoint(int which, int when) const {
        if (which == 5) return lived_view();
        if (which == 1) return {{-545, 11, -560}, 3.25f, -0.04f};
        if (which == 2) return {{-640, 55, -640}, -1.62f, -0.30f};
        if (which == 3) return {{-1150, 120, -250}, -0.12f, -0.14f};
        Float3 l = light_direction(when);
        Camera street = tour(0);
        return {{street.eye.x, 40, street.eye.z}, std::atan2(l.z, l.x), std::min(std::asin(l.y), 0.45f) - 0.06f};
    }

    // The tour drives along the longest street; the default view of the viewer.
    Camera tour(float distance) const {
        float from = 0.3f * city.camera.at.back() + distance;
        auto a = city.camera.sample(from), b = city.camera.sample(from + 25.0f);
        return {{a[0], 3.0f, a[1]}, std::atan2(b[1] - a[1], b[0] - a[0]), 0.03f};
    }
};

static double percentile(std::vector<double> v, double p) {
    if (v.empty()) return 0;
    std::sort(v.begin(), v.end());
    return v[size_t(double(v.size() - 1) * p)];
}

static std::string memory_line(const Gpu& g) {
    DXGI_QUERY_VIDEO_MEMORY_INFO local{};
    g.adapter->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &local);
    return "graphics_memory_MB=" + std::to_string(local.CurrentUsage >> 20) + " budget_MB=" + std::to_string(local.Budget >> 20);
}

// Upscaling: what it costs in motion, and how close a still frame comes to native.
static int upscale(World& w, const std::string& images, bool stills) {
    struct Run { const char* name; uint32_t width, height, out_width, out_height; };
    const Run runs[] = {{"4k-native", 3840, 2160, 3840, 2160},     {"4k-from-1440p", 2560, 1440, 3840, 2160},
                        {"4k-from-1080p", 1920, 1080, 3840, 2160}, {"1440p-native", 2560, 1440, 2560, 1440},
                        {"1440p-from-1080p", 1920, 1080, 2560, 1440}};
    for (int when : {0, 1}) {
        if (!stills) break;
        // Still frames first, with time stopped, so every size sees the same scene.
        for (const Run& run : runs) {
            w.resize(run.width, run.height, run.out_width, run.out_height);
            for (int i = 0; i < 600; ++i) {
                w.render(w.tour(0), 0, when);
                bool waiting = false;
                for (int c = 0; c < CHUNKS; ++c)
                    waiting |= w.chunks[c].state != 2 && World::chunk_distance(c, w.tour(0).eye.x, w.tour(0).eye.z) < LOAD;
                if (!waiting && i > 200) break;
                if (waiting) Sleep(2);
            }
            w.save(images + "/still-" + run.name + (when ? "-sunset" : "-night") + ".ppm");
        }
    }
    const int order[] = {1, 2, 3, 4, 0};
    for (int index : order) {
        const Run& run = runs[index];
        const int frames = index == 0 ? 120 : 900;
        w.resize(run.width, run.height, run.out_width, run.out_height);
        for (int i = 0; i < 100; ++i) w.render(w.tour(0), 0, 0);
        std::vector<double> gpu, taa;
        int over16 = 0;
        for (int i = 0; i < frames; ++i) {
            double begin = now_ms();
            auto t = w.render(w.tour(8.0f * float(i) / 60.0f), 1.0f / 60.0f, 0);
            gpu.push_back(t.gpu_ms);
            taa.push_back(t.stage[TIMESTAMPS - 2]);
            over16 += std::max(t.gpu_ms, t.cpu_ms) > 16.6;
            double wait = 1000.0 / 60.0 - (now_ms() - begin);
            if (wait > 1.5) Sleep(DWORD(wait));
        }
        std::printf("run=%s frames=%d render=%ux%u output=%ux%u gpu_p50=%.2f gpu_p99=%.2f upscale_p50=%.2f frames_over_16.6ms=%d %s\n", run.name, frames, run.width,
                    run.height, run.out_width, run.out_height, percentile(gpu, 0.5), percentile(gpu, 0.99), percentile(taa, 0.5), over16,
                    memory_line(w.g).c_str());
        std::fflush(stdout);
    }
    return 0;
}

// One picture, no window: shot <out.ppm> <time of day> <viewpoint, 0 = street> <frames>
static int shot(World& w, const std::string& out, int when, int view, int frames, float speed = 0) {
    w.resize(1920, 1080);
    auto camera = view ? w.viewpoint(view, when) : w.tour(0);
    for (int i = 0; i < frames; ++i) {
        if (const char* at = std::getenv("VALK_CRASH")) // send the truck into the building at this frame
            if (i == std::atoi(at)) w.crash();
        // With a speed, the camera drives along the street and the last eight frames are kept.
        if (speed > 0) camera = w.tour(speed * float(i) / 60.0f);
        w.render(camera, 1.0f / 60.0f, when);
        if (speed > 0 && i >= frames - 8) w.save(out + "." + std::to_string(i - (frames - 8)));
        bool waiting = false;
        for (int c = 0; c < CHUNKS; ++c)
            waiting |= w.chunks[c].state != 2 && World::chunk_distance(c, camera.eye.x, camera.eye.z) < LOAD;
        if (waiting) Sleep(2);
    }
    std::printf("light=%.4f exposure=%.2f textures_MB=%.0f loaded=%u evicted=%u decor=%zu %s\n", w.average_light, w.exposure,
                double(w.texture_resident + w.texture_low) / 1e6, w.texture_loads, w.texture_evictions, w.decor.size(), memory_line(w.g).c_str());
    w.save(out);
    return 0;
}

// Writes what is on screen from the street viewpoint, for building the same scene elsewhere:
// every mesh, every shown placement, the lamps, the sun for each time of day and the camera.
static int export_scene(World& w, const std::string& out) {
    w.resize(1920, 1080);
    const Camera camera = w.tour(0);
    for (int i = 0; i < 300; ++i) {
        w.render(camera, 1.0f / 60.0f, 0);
        bool waiting = false;
        for (int c = 0; c < CHUNKS; ++c)
            waiting |= w.chunks[c].state != 2 && World::chunk_distance(c, camera.eye.x, camera.eye.z) < LOAD;
        if (waiting) Sleep(2);
    }
    std::vector<std::pair<std::string, MeshData>> meshes;
    std::map<uint32_t, uint32_t> by_buffer; // the GPU buffer a placement draws -> its mesh
    auto add = [&](const Mesh& m, const std::string& name, const MeshData& data) {
        by_buffer[m.srv] = uint32_t(meshes.size());
        meshes.emplace_back(name, data);
    };
    void* scratch = VirtualAlloc(nullptr, 64 << 20, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    for (int c = 0; c < CHUNKS; ++c) {
        const bool coarse = w.chunks[c].state != 2;
        const ChunkEntry& e = w.city.chunks[c];
        const uint32_t nv = coarse ? e.coarse_vertices : e.vertices, nt = coarse ? e.coarse_triangles : e.triangles;
        if (!nt) continue;
        w.loader.read(coarse ? e.coarse_offset : e.offset, scratch, align_up(nv * sizeof(Vertex) + nt * 16ull, 4096));
        auto* base = static_cast<const std::byte*>(scratch);
        auto* vertices = reinterpret_cast<const Vertex*>(base);
        auto* indices = reinterpret_cast<const uint32_t*>(base + nv * sizeof(Vertex));
        MeshData data;
        data.vertices.assign(vertices, vertices + nv);
        data.indices.assign(indices, indices + nt * 3ull);
        data.materials.assign(indices + nt * 3ull, indices + nt * 4ull);
        add(coarse ? w.coarse[c] : w.chunks[c].mesh, "chunk_" + std::to_string(c), data);
    }
    VirtualFree(scratch, 0, MEM_RELEASE);
    const MeshData prop_data[] = {make_tree(), make_palm(), make_tank(), make_panel(), make_fountain(), make_sailboat(), make_motorboat(), make_umbrella()};
    const char* prop_names[] = {"tree", "palm", "tank", "panel", "fountain", "sailboat", "motorboat", "umbrella"};
    for (int i = 0; i < 8; ++i) add(w.props[size_t(i)], prop_names[i], prop_data[i]);
    for (size_t i = 0; i < w.models.size(); ++i) add(w.model_meshes[i], w.models[i].name, w.models[i].mesh);
    const MeshData person = make_person();
    for (int i = 0; i < POSES; ++i) add(w.poses[size_t(i)], "person_" + std::to_string(i), posed(person, 6.2831853f * float(i) / POSES));
    add(w.cyclist, "cyclist", make_cyclist());
    add(w.car, "car", make_car());
    add(w.crate, "crate", make_crate());
    add(w.wrecker, "wrecker", make_wrecker());
    add(w.surroundings, "surroundings", make_surroundings());
    for (size_t i = 0; i < w.skinned.size(); ++i) by_buffer[w.skinned[i].srv] = by_buffer.at(w.poses[i % POSES].srv);

    std::ofstream f(out, std::ios::binary);
    auto put = [&](const void* data, size_t bytes) { f.write(static_cast<const char*>(data), std::streamsize(bytes)); };
    auto u32 = [&](uint32_t v) { put(&v, 4); };
    u32(uint32_t(meshes.size()));
    for (auto& [name, m] : meshes) {
        char fixed[32] = {};
        std::memcpy(fixed, name.data(), std::min(name.size(), sizeof fixed - 1));
        put(fixed, sizeof fixed);
        u32(uint32_t(m.vertices.size()));
        u32(uint32_t(m.materials.size()));
        put(m.vertices.data(), m.vertices.size() * sizeof(Vertex));
        put(m.indices.data(), m.indices.size() * 4);
        put(m.materials.data(), m.materials.size() * 4);
    }
    struct Placed { uint32_t mesh, tint; float m[12]; };
    std::vector<Placed> placed;
    for (uint32_t i = 0; i < w.instance_count; ++i) {
        const Instance& in = w.shadow[i];
        if (!in.meshlet_count) continue;
        const bool prop = i >= w.first_prop && i < w.first_decor, decor = i >= w.first_decor && i < w.first_dynamic;
        const float dx = in.world.m[0][3] - camera.eye.x, dz = in.world.m[2][3] - camera.eye.z;
        if ((prop || i >= w.first_dynamic) && dx * dx + dz * dz > DRAW_PROPS * DRAW_PROPS) continue;
        if (decor && dx * dx + dz * dz > 170.0f * 170.0f) continue;
        Placed p{by_buffer.at(in.buffer), in.tint, {}};
        std::memcpy(p.m, in.world.m, sizeof p.m);
        placed.push_back(p);
    }
    u32(uint32_t(placed.size()));
    put(placed.data(), placed.size() * sizeof(Placed));
    std::vector<Light> lit;
    for (const Light& l : w.all_lights)
        if (std::hypot(l.pos.x - camera.eye.x, l.pos.z - camera.eye.z) < 350) lit.push_back(l);
    u32(uint32_t(lit.size()));
    put(lit.data(), lit.size() * sizeof(Light));
    put(&camera, sizeof camera);
    for (int when = 0; when < 3; ++when) {
        w.set_frame(camera, when);
        put(w.frame.sun_dir, 12);
        put(w.frame.sun_color, 12);
    }
    std::printf("exported meshes=%zu placements=%zu lights=%zu\n", meshes.size(), placed.size(), lit.size());
    return f ? 0 : 1;
}

static int bench(World& w, const std::string& images) {
    struct Run { const char* name; int when; uint32_t width, height; float speed; int view; };
    const Run runs[] = {{"night", 0, 2560, 1440, 8, 0},        {"sunset", 1, 2560, 1440, 8, 0},       {"day", 2, 2560, 1440, 8, 0},
                        {"night-1080p", 0, 1920, 1080, 8, 0},  {"night-fast", 0, 2560, 1440, 100, 0}, {"beach-sunset", 1, 2560, 1440, 0, 1},
                        {"marina-day", 2, 2560, 1440, 0, 2},   {"sea-city-sunset", 1, 2560, 1440, 0, 3}, {"sky-night", 0, 2560, 1440, 0, 4}};
    const bool brief = std::getenv("VALK_BRIEF") != nullptr; // only the 1440p sunset flight
    for (const Run& run : runs) {
        if (brief && std::strcmp(run.name, "sunset") != 0) continue;
        w.resize(run.width, run.height);
        auto camera = [&](float distance) { return run.view ? w.viewpoint(run.view, run.when) : w.tour(distance); };
        // Let streaming settle at the start point, then fly.
        for (int i = 0; i < 400; ++i) {
            w.render(camera(0), 0, run.when);
            bool waiting = false;
            for (int c = 0; c < CHUNKS; ++c)
                waiting |= w.chunks[c].state != 2 && World::chunk_distance(c, camera(0).eye.x, camera(0).eye.z) < LOAD;
            if (!waiting && i > 30) break;
            Sleep(2);
        }
        const double cpu_before = process_cpu_seconds(), wall_before = now_ms();
        std::map<std::string, std::vector<double>> stats;
        int over16 = 0, over33 = 0, built = 0;
        const uint32_t loads_before = w.texture_loads, evicted_before = w.texture_evictions;
        const int frames = run.view ? 300 : 900;
        for (int i = 0; i < frames; ++i) {
            double begin = now_ms();
            auto t = w.render(camera(run.speed * float(i) / 60.0f), 1.0f / 60.0f, run.when);
            double frame_ms = now_ms() - begin;
            stats["gpu"].push_back(t.gpu_ms);
            stats["cpu_update"].push_back(t.cpu_ms);
            stats["physics"].push_back(t.physics_ms);
            if (w.game_work) stats["gamework"].push_back(w.game_work->wait());
            stats["frame_serial"].push_back(frame_ms);
            stats["meshlets_k"].push_back(t.meshlets / 1000.0);
            for (int s = 0; s < TIMESTAMPS - 1; ++s) stats[STAGE_NAMES[s]].push_back(t.stage[s]);
            over16 += std::max(t.gpu_ms, t.cpu_ms) > 16.6;
            over33 += std::max(t.gpu_ms, t.cpu_ms) > 33.3;
            built += t.built_chunks;
            double wait = 1000.0 / 60.0 - (now_ms() - begin);
            if (wait > 1.5) Sleep(DWORD(wait));
        }
        std::printf("light=%.4f exposure=%.2f textures_MB=%.0f loaded=%u evicted=%u decor=%zu\n", w.average_light, w.exposure,
                    double(w.texture_resident + w.texture_low) / 1e6, w.texture_loads - loads_before, w.texture_evictions - evicted_before, w.decor.size());
        std::printf("run=%s size=%ux%u instances=%u chunks_built=%d frames_over_16.6ms=%d frames_over_33ms=%d %s\n", run.name, run.width, run.height,
                    w.instance_count, built, over16, over33, memory_line(w.g).c_str());
        std::printf("cores_busy=%.2f\n", (process_cpu_seconds() - cpu_before) / ((now_ms() - wall_before) / 1000.0));
        for (auto& [name, v] : stats) std::printf("  %-18s p50=%.2f p99=%.2f max=%.2f\n", name.c_str(), percentile(v, 0.5), percentile(v, 0.99), percentile(v, 1.0));
        std::fflush(stdout);
        w.save(images + "/" + run.name + ".ppm");
    }
    return 0;
}

// The module's vehicles without a window: how the traffic drives, then each of your
// vehicles driven by a script of key presses.
static int drive_test(World& w, const std::string& images, int seconds) {
    if (!w.fleet.host) return std::fprintf(stderr, "no module vehicles (PhysX only)\n"), 1;
    w.resize(1280, 720);
    const Camera street = w.tour(0);
    std::vector<double> physics, cpu;
    for (int i = 0; i < seconds * 60; ++i) {
        auto t = w.render(street, 1.0f / 60.0f, 1);
        physics.push_back(t.physics_ms);
        cpu.push_back(t.cpu_ms);
    }
    w.sync();
    const Fleet::Tally& n = w.fleet.tally;
    int spawned = 0, over = 0;
    uint64_t hash = 14695981039346656037ull;
    for (const auto& d : w.fleet.drivers) {
        if (d.vehicle < 0) continue;
        ++spawned;
        const float* q = d.state.rotation;
        over += 1 - 2 * (q[0] * q[0] + q[2] * q[2]) < 0.5f;
        for (float v : d.state.position) {
            uint32_t bits;
            std::memcpy(&bits, &v, 4);
            hash = (hash ^ bits) * 1099511628211ull;
        }
    }
    std::printf("traffic seconds=%d cars=%zu spawned=%d mean_speed=%.2f stopped_share=%.3f lane_error_mean=%.2f lane_error_worst=%.1f\n", seconds,
                w.fleet.drivers.size(), spawned, n.speed / std::max(n.samples, 1l), double(n.stopped) / std::max(n.samples, 1l),
                n.error / std::max(n.samples, 1l), n.worst_error);
    std::printf("traffic put_back stuck=%d strayed=%d tipped=%d street_ends=%d on_their_side_now=%d\n", n.stuck, n.strayed, n.tipped, n.route_end, over);
    std::printf("traffic physics_ms p50=%.2f p99=%.2f cpu_update_ms p50=%.2f p99=%.2f state_hash=%016llx\n", percentile(physics, 0.5),
                percentile(physics, 0.99), percentile(cpu, 0.5), percentile(cpu, 0.99), static_cast<unsigned long long>(hash));

    struct Phase { const char* name; Keys keys; float seconds; };
    const Phase phases[] = {{"throttle", {true, false, false, false, false}, 3.0f},   {"right", {true, false, false, true, false}, 1.0f},
                            {"left", {true, false, true, false, false}, 1.0f},        {"brake", {false, true, false, false, false}, 2.0f},
                            {"reverse", {false, true, false, false, false}, 2.0f},    {"handbrake", {false, false, false, false, true}, 2.0f}};
    const char* kinds[] = {"car", "motorcycle", "tank"};
    auto run = [&](const Keys& keys, float time) {
        for (int i = 0; i < int(time * 60); ++i) {
            w.sync();
            w.fleet.control(keys, 1.0f / 60.0f);
            Camera camera = street;
            w.chase(camera, 0, 0);
            w.render(camera, 1.0f / 60.0f, 1);
        }
        w.sync();
    };
    auto read = [&](VhState& s, float& yaw, float& up) {
        w.fleet.mine_state(1.0f, s);
        const Float3 f = vehicle_forward(s.rotation);
        yaw = std::atan2(f.x, f.z);
        up = 1 - 2 * (s.rotation[0] * s.rotation[0] + s.rotation[2] * s.rotation[2]);
    };
    for (int k = 0; k < VEHICLE_KINDS; ++k) {
        w.sync();
        w.fleet.kind = k;
        w.fleet.take(w.city.camera, street.eye.x, street.eye.z);
        run({}, 1.5f);
        for (const Phase& phase : phases) {
            VhState before{}, after{};
            float yaw0, yaw1, up0, up1;
            read(before, yaw0, up0);
            run(phase.keys, phase.seconds);
            read(after, yaw1, up1);
            const Float3 f = vehicle_forward(after.rotation);
            std::printf("you %-10s %-9s speed_along=%.1f m/s moved=%.1f m turned_right=%.0f deg gear=%d wheels_down=%d upright=%.2f\n", kinds[k], phase.name,
                        after.velocity[0] * f.x + after.velocity[2] * f.z,
                        std::hypot(after.position[0] - before.position[0], after.position[2] - before.position[2]),
                        -std::remainder(yaw1 - yaw0, 6.2831853f) * 57.2958f, after.gear, after.wheels_on_ground, up1);
            if (std::strcmp(phase.name, "right") == 0) w.save(images + "/drive-" + kinds[k] + ".ppm");
        }
        // Straight at twenty building walls: none may be crossed. No pictures are needed.
        int tried = 0, reached = 0, crossed = 0;
        const Camera near_here = w.tour(0);
        for (size_t i = 0; i < w.walls.size() && tried < 20; ++i) {
            const Wall& wall = w.walls[i];
            if (wall.half[0] < 4 || wall.half[1] < 1.5f) continue;
            if (std::hypot(wall.position[0] - near_here.eye.x, wall.position[2] - near_here.eye.z) > 500) continue;
            const float turn = 2 * std::atan2(wall.rotation[1], wall.rotation[3]);
            const float ax = std::cos(turn), az = -std::sin(turn), nx = std::sin(turn), nz = std::cos(turn);
            const float back = 8 + BOX_LENGTH[k];
            const float at[3] = {wall.position[0] + nx * back, SPAWN_HEIGHT[k], wall.position[2] + nz * back};
            w.sync();
            vh_place(w.fleet.host, w.fleet.mine[k], at, std::atan2(-nx, -nz));
            ++tried;
            float closest = back;
            bool through = false;
            for (int frame = 0; frame < 180; ++frame) {
                w.fleet.control({true, false, false, false, false}, 1.0f / 60.0f);
                w.fleet.think(1.0f / 60.0f, w.city.cars, w.obstacles());
                w.physics_clock = 0;
                w.step_physics(1.0f / 60.0f);
                VhState s{};
                w.fleet.mine_state(1.0f, s);
                const float dx = s.position[0] - wall.position[0], dz = s.position[2] - wall.position[2];
                if (std::fabs(dx * ax + dz * az) > wall.half[0]) continue; // past the end of it
                const float out = dx * nx + dz * nz;
                closest = std::min(closest, out);
                through |= out < 0;
            }
            reached += closest < BOX_LENGTH[k] + 1.5f;
            crossed += through;
        }
        std::printf("you %-10s walls_tried=%d reached=%d crossed=%d\n", kinds[k], tried, reached, crossed);
        w.fleet.driving = false;
    }
    return 0;
}

static LRESULT CALLBACK view_proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_DESTROY || (m == WM_KEYDOWN && wp == VK_ESCAPE)) { PostQuitMessage(0); return 0; }
    return DefWindowProcW(h, m, wp, lp);
}

static int view(World& w, uint32_t width, uint32_t height, uint32_t out_width, uint32_t out_height, int limit, const std::string& shot) {
    Gpu& g = w.g;
    w.resize(width, height, out_width, out_height);
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    WNDCLASSW wc{};
    wc.lpfnWndProc = view_proc;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"valkyrie_combined";
    wc.hCursor = LoadCursorW(nullptr, reinterpret_cast<LPCWSTR>(IDC_ARROW));
    RegisterClassW(&wc);
    const int sw = GetSystemMetrics(SM_CXSCREEN), sh = GetSystemMetrics(SM_CYSCREEN);
    const double fit = std::min({1.0, 0.85 * sw / w.out_width, 0.85 * sh / w.out_height});
    RECT rect{0, 0, LONG(w.out_width * fit), LONG(w.out_height * fit)};
    AdjustWindowRect(&rect, WS_OVERLAPPEDWINDOW, FALSE);
    HWND window = CreateWindowW(wc.lpszClassName, L"Valkyrie spike 9", WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT, CW_USEDEFAULT,
                                rect.right - rect.left, rect.bottom - rect.top, nullptr, nullptr, wc.hInstance, nullptr);
    DXGI_SWAP_CHAIN_DESC1 sd{};
    sd.Width = w.out_width;
    sd.Height = w.out_height;
    sd.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    sd.SampleDesc.Count = 1;
    sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    sd.BufferCount = 2;
    sd.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    sd.Scaling = DXGI_SCALING_STRETCH;
    ComPtr<IDXGISwapChain1> first;
    CHECK(g.factory->CreateSwapChainForHwnd(g.queue.Get(), window, &sd, nullptr, nullptr, &first));
    ComPtr<IDXGISwapChain3> chain;
    CHECK(first.As(&chain));

    Camera camera = w.tour(0);
    int when = 1, frames = 0, shown = 0; // sunset unless 1 or 3 is pressed
    bool tour = true, paused = false, was_t = false, was_p = false, was_v = false, looking = false;
    bool was_c = false, was_x = false, was_f = false, was_m = false, was_r = false;
    float orbit_yaw = 0, orbit_pitch = 0;
    int place_index = 0;
    POINT last_mouse{};
    float travelled = 0;
    double since_title = 0;
    auto last = std::chrono::steady_clock::now();
    MSG msg{};
    while (true) {
        while (PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) return 0;
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        auto now = std::chrono::steady_clock::now();
        const float dt = std::min(std::chrono::duration<float>(now - last).count(), 0.05f);
        last = now;
        const bool focus = GetForegroundWindow() == window;
        auto down = [&](int key) { return focus && (GetAsyncKeyState(key) & 0x8000) != 0; };
        if (down('1')) when = 0;
        if (down('2')) when = 1;
        if (down('3')) when = 2;
        const bool t_key = down('T'), p_key = down('P');
        if (p_key && !was_p) paused = !paused;
        POINT mouse{};
        GetCursorPos(&mouse);
        const bool drag = down(VK_RBUTTON) || down(VK_LBUTTON);
        const float mouse_dx = float(mouse.x - last_mouse.x), mouse_dy = float(mouse.y - last_mouse.y);
        if (drag && looking) {
            camera.yaw += mouse_dx * 0.004f;
            camera.pitch -= mouse_dy * 0.004f;
        }
        const bool was_looking = looking;
        looking = drag;
        last_mouse = mouse;
        camera.yaw += (float(down(VK_RIGHT)) - float(down(VK_LEFT))) * 1.8f * dt;
        camera.pitch += (float(down(VK_UP)) - float(down(VK_DOWN))) * 1.2f * dt;
        camera.pitch = std::clamp(camera.pitch, -1.45f, 1.45f);
        const float forward = float(down('W')) - float(down('S')), side = float(down('D')) - float(down('A')), lift = float(down('E')) - float(down('Q'));
        const bool was_t_before = was_t;
        if (t_key && !was_t) tour = !tour;
        if (forward != 0 || side != 0 || lift != 0 || drag) tour = false;
        was_t = t_key;
        was_p = p_key;
        // Driving: F takes or leaves a vehicle, M changes its kind, R stands it up.
        const bool f_key = down('F'), m_key = down('M'), r_key = down('R');
        if (w.fleet.host) {
            w.sync(); // vehicles are only touched while the physics thread is idle
            if (f_key && !was_f) {
                if (w.fleet.driving) w.fleet.driving = false;
                else w.fleet.take(w.city.camera, camera.eye.x, camera.eye.z);
                orbit_yaw = orbit_pitch = 0;
                if (w.fleet.driving) tour = false;
            }
            if (m_key && !was_m) w.fleet.next_kind();
            if (r_key && !was_r) w.fleet.upright();
            if ((t_key && !was_t_before) || down('V') || down('B')) w.fleet.driving = false;
        }
        was_f = f_key;
        was_m = m_key;
        was_r = r_key;
        const bool b_key = down('B'), c_key = down('C'), x_key = down('X');
        if (b_key) { camera = w.lived_view(); tour = false; }
        if (c_key && !was_c) w.crash();
        if (x_key && !was_x) w.reset_building();
        was_c = c_key;
        was_x = x_key;
        const bool v_key = down('V');
        if (v_key && !was_v) {
            place_index = (place_index + 1) % 5;
            if (place_index) camera = w.viewpoint(place_index, when);
            tour = place_index == 0;
        }
        was_v = v_key;
        if (w.fleet.host && w.fleet.driving) {
            tour = false;
            w.fleet.control({down('W'), down('S'), down('A'), down('D'), down(VK_SPACE)}, dt);
            if (drag && was_looking) { orbit_yaw += mouse_dx * 0.004f; orbit_pitch -= mouse_dy * 0.004f; }
            orbit_yaw += (float(down(VK_RIGHT)) - float(down(VK_LEFT))) * 1.8f * dt;
            orbit_pitch = std::clamp(orbit_pitch + (float(down(VK_UP)) - float(down(VK_DOWN))) * 1.2f * dt, -0.9f, 0.5f);
            w.chase(camera, orbit_yaw, orbit_pitch);
        } else if (tour) {
            travelled += paused ? 0 : dt * 8;
            camera = w.tour(travelled);
        } else {
            const float speed = (down(VK_SHIFT) ? 90.0f : 15.0f) * dt;
            camera.eye.x += (std::cos(camera.yaw) * forward - std::sin(camera.yaw) * side) * speed;
            camera.eye.z += (std::sin(camera.yaw) * forward + std::cos(camera.yaw) * side) * speed;
            camera.eye.y = std::max(0.5f, camera.eye.y + lift * speed + std::sin(camera.pitch) * forward * speed);
        }
        auto t = w.render(camera, paused ? 0.0f : dt, when);

        ComPtr<ID3D12Resource> back;
        CHECK(chain->GetBuffer(chain->GetCurrentBackBufferIndex(), IID_PPV_ARGS(&back)));
        g.submit([&] {
            auto b = Gpu::transition(back.Get(), D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST);
            g.cmd->ResourceBarrier(1, &b);
            D3D12_TEXTURE_COPY_LOCATION from{w.output.res.Get(), D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
            from.PlacedFootprint.Footprint = {DXGI_FORMAT_R8G8B8A8_UNORM, w.out_width, w.out_height, 1, w.out_width * 4};
            D3D12_TEXTURE_COPY_LOCATION to{back.Get(), D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
            g.cmd->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
            std::swap(b.Transition.StateBefore, b.Transition.StateAfter);
            g.cmd->ResourceBarrier(1, &b);
        });
        CHECK(chain->Present(1, 0));
        ++frames;
        since_title += dt;
        if (since_title > 0.5) {
            const char* names[] = {"Night", "Sunset", "Midday"};
            wchar_t title[320];
            swprintf_s(title, L"%hs  %ux%u -> %ux%u  GPU %.1f ms  CPU %.1f ms  physics %.1f ms  %.0f fps  |  WASD, Q/E, drag, Shift, 1 night 2 sunset 3 day, V viewpoints, F drive, T tour, P pause",
                       names[when], width, height, w.out_width, w.out_height, t.gpu_ms, t.cpu_ms, t.physics_ms, frames / since_title);
            VhState mine;
            if (w.fleet.host && (w.sync(), w.fleet.mine_state(1.0f, mine))) {
                const char* kinds[] = {"Car", "Motorcycle", "Tank"};
                swprintf_s(title, L"%hs  %.0f km/h  gear %d  |  W throttle, S brake and reverse, A/D steer, Space handbrake, M next vehicle, R upright, F leave  |  %.0f fps",
                           kinds[w.fleet.kind], std::hypot(mine.velocity[0], mine.velocity[2]) * 3.6f, mine.gear, frames / since_title);
            }
            SetWindowTextW(window, title);
            std::printf("gpu=%.1f cpu=%.1f physics=%.1f fps=%.0f\n", t.gpu_ms, t.cpu_ms, t.physics_ms, frames / since_title);
            since_title = 0;
            frames = 0;
        }
        if (limit && ++shown >= limit) {
            w.save(shot);
            DestroyWindow(window);
        }
    }
}

int wmain(int argc, wchar_t** argv) {
    if (argc < 4) return std::fprintf(stderr, "usage: combined view|bench <city.bin> <shader dir> [...]\n"), 1;
    auto narrow = [](const wchar_t* s) {
        std::string out;
        for (; *s; ++s) out += char(*s);
        return out;
    };
    const std::wstring mode = argv[1], path = argv[2];
    City city(path);
    Gpu g;
    std::printf("device: %s\n", g.name.c_str());
    double begin = now_ms();
    // The exported scene is the one Unreal was compared with: kinematic traffic.
    World world(g, city, path, narrow(argv[3]), mode != L"export");
    std::printf("loaded in %.1f s: %zu props, %zu cars, %zu people, %zu cyclists, %s\n", (now_ms() - begin) / 1000, city.props.size(),
                city.cars.size(), city.people.size(), city.bikes.size(), memory_line(g).c_str());
    std::fflush(stdout);
    if (mode == L"export" && argc >= 5) return export_scene(world, narrow(argv[4]));
    if (mode == L"shot" && argc >= 8) return shot(world, narrow(argv[4]), _wtoi(argv[5]), _wtoi(argv[6]), _wtoi(argv[7]), argc >= 9 ? float(_wtof(argv[8])) : 0);
    if (mode == L"bench" && argc >= 5) return bench(world, narrow(argv[4]));
    if (mode == L"drive" && argc >= 5) return drive_test(world, narrow(argv[4]), argc >= 6 ? _wtoi(argv[5]) : 60);
    if (mode == L"upscale" && argc >= 5) return upscale(world, narrow(argv[4]), argc < 6);
    uint32_t width = 2560, height = 1440;
    if (argc >= 6 && argv[4][0] != L'-') {
        width = uint32_t(_wtoi(argv[4])) & ~63u;
        height = uint32_t(_wtoi(argv[5])) & ~7u;
    }
    uint32_t out_width = 0, out_height = 0;
    for (int i = 4; i + 2 < argc; ++i)
        if (std::wstring(argv[i]) == L"--output") {
            out_width = uint32_t(_wtoi(argv[i + 1])) & ~63u;
            out_height = uint32_t(_wtoi(argv[i + 2])) & ~7u;
        }
    int limit = 0;
    std::string shot;
    for (int i = 4; i + 2 < argc; ++i)
        if (std::wstring(argv[i]) == L"--frames") {
            limit = _wtoi(argv[i + 1]);
            shot = narrow(argv[i + 2]);
        }
    return view(world, width, height, out_width, out_height, limit, shot);
}
