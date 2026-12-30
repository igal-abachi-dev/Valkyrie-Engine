// The same driving tests on both engines.
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdint>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

#include "cars.h"

using Make = Cars* (*)(int, float, int);

static void report(const char* engine, const char* test, const std::string& value) {
    std::printf("%-6s %-44s %s\n", engine, test, value.c_str());
    std::fflush(stdout);
}
template <class... A>
static std::string text(const char* f, A... a) {
    char b[200];
    std::snprintf(b, sizeof b, f, a...);
    return b;
}
static void run(Cars& c, int ticks, float throttle, float steer, float brake) {
    for (int t = 0; t < ticks; ++t) {
        c.input(0, throttle, steer, brake);
        c.step();
    }
}
/// Full throttle until the speed is reached; returns the seconds taken, or -1 after 60 s.
static float accelerate(Cars& c, float target) {
    for (int t = 1; t <= 3600; ++t) {
        c.input(0, 1.0f, 0.0f, 0.0f);
        c.step();
        if (c.state(0).speed >= target) return float(t) / 60.0f;
    }
    return -1.0f;
}

static void driving(const char* engine, Make make) {
    {
        std::unique_ptr<Cars> c(make(1, 0, 1));
        run(*c, 120, 0, 0, 1);
        const CarState a = c->state(0);
        run(*c, 480, 0, 0, 1);
        const CarState b = c->state(0);
        report(engine, "rest: centre of mass height", text("%.3f m", b.pos[1]));
        report(engine, "rest: creep over 8 s with brake on", text("%.4f m", std::hypot(b.pos[0] - a.pos[0], b.pos[2] - a.pos[2])));
    }
    {
        std::unique_ptr<Cars> c(make(1, 0, 1));
        run(*c, 120, 0, 0, 1);
        const CarState start = c->state(0);
        const float seconds = accelerate(*c, 27.78f);
        const CarState fast = c->state(0);
        report(engine, "0 to 100 km/h (grip limit: not under 2.8 s)", seconds < 0 ? text("not reached, %.1f m/s", fast.speed) : text("%.2f s", seconds));
        report(engine, "  sideways wander while accelerating", text("%.3f m over %.0f m", std::fabs(fast.pos[0] - start.pos[0]), fast.pos[2] - start.pos[2]));
        int ticks = 0;
        while (c->state(0).speed > 0.5f && ticks < 3600) {
            run(*c, 1, 0, 0, 1);
            ++ticks;
        }
        report(engine, "braking 100 km/h to stop (grip limit 39 m)", text("%.1f m in %.2f s", c->state(0).pos[2] - fast.pos[2], ticks / 60.0f));
    }
    {
        // Low speed, constant steering: compare with the turning circle of a car that does not slide.
        std::unique_ptr<Cars> c(make(1, 0, 1));
        run(*c, 120, 0, 0, 1);
        const float steer = 0.3f;
        float speed = 0, yaw = 0;
        for (int t = 0; t < 1200; ++t) {
            const float error = 5.0f - c->state(0).speed;
            run(*c, 1, std::clamp(error * 0.3f, 0.0f, 0.6f), steer, error < -0.5f ? 0.2f : 0.0f);
            if (t >= 900) {
                speed += std::fabs(c->state(0).speed) / 300.0f;
                yaw += std::fabs(c->state(0).yaw_rate) / 300.0f;
            }
        }
        const float wheelbase = 2.863f, rear = 1.594f, angle = steer * 0.5236f;
        const float truth = std::hypot(wheelbase / std::tan(angle), rear);
        report(engine, "turn radius at 5 m/s", yaw > 1e-3f ? text("%.2f m (no-slip geometry %.2f m, %+.1f %%)", speed / yaw, truth, (speed / yaw - truth) / truth * 100) : std::string("does not turn"));
    }
    {
        std::unique_ptr<Cars> c(make(1, 0, 1));
        run(*c, 120, 0, 0, 1);
        accelerate(*c, 25.0f);
        float worst_up = 1.0f, lateral = 0, heading = 0;
        for (int t = 0; t < 360; ++t) {
            run(*c, 1, 0.5f, 0.6f, 0.0f);
            const CarState s = c->state(0);
            worst_up = std::min(worst_up, s.up_y);
            // How fast the direction of travel turns, over half a second, times the speed. Unlike
            // the car's own turn rate, this is not inflated when the car slides or spins.
            if (t % 30 == 29) {
                const float now = std::atan2(s.velocity[0], s.velocity[2]);
                float turned = std::fabs(now - heading);
                turned = std::min(turned, 6.2831853f - turned);
                heading = now;
                if (t >= 90) lateral = std::max(lateral, std::hypot(s.velocity[0], s.velocity[2]) * turned / 0.5f);
            }
        }
        report(engine, "hard turn at 90 km/h: cornering", text("%.1f m/s2 (grip limit 9.8)", lateral));
        report(engine, "  most tilted (1 = upright, <0 = rolled)", text("%.2f", worst_up));
    }
    {
        std::unique_ptr<Cars> c(make(1, 20.0f, 1));
        run(*c, 120, 0, 0, 1);
        const CarState a = c->state(0);
        run(*c, 600, 0, 0, 1);
        report(engine, "parked on a 20 degree hill for 10 s, rolled", text("%.3f m", std::fabs(c->state(0).pos[2] - a.pos[2])));
    }
}

static uint64_t traffic(Make make, int count, int threads, double& ms) {
    std::unique_ptr<Cars> c(make(count, 0, threads));
    double total = 0;
    for (int t = 0; t < 600; ++t) {
        for (int i = 0; i < count; ++i) c->input(i, t < 60 ? 0.0f : 0.4f, i % 2 ? 0.2f : -0.2f, t < 60 ? 1.0f : 0.0f);
        const auto begin = std::chrono::steady_clock::now();
        c->step();
        total += std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - begin).count();
    }
    ms = total / 600;
    uint64_t h = 0xCBF29CE484222325ull;
    for (int i = 0; i < count; ++i) {
        const CarState s = c->state(i);
        for (float f : {s.pos[0], s.pos[1], s.pos[2], s.velocity[0], s.velocity[1], s.velocity[2]}) {
            uint32_t bits;
            std::memcpy(&bits, &f, 4);
            h = (h ^ bits) * 0x100000001B3ull;
        }
    }
    return h;
}

int main() {
    const std::pair<const char*, Make> engines[] = {{"jolt", make_jolt}, {"physx", make_physx}, {"physx*", make_physx_road}};
    for (auto [name, make] : engines) driving(name, make);
    for (auto [name, make] : engines) {
        double one, eight, again;
        const uint64_t a = traffic(make, 200, 1, one), b = traffic(make, 200, 8, eight), c = traffic(make, 200, 8, again);
        report(name, "200 cars, per step, 1 thread", text("%.2f ms", one));
        report(name, "200 cars, per step, 8 threads", text("%.2f ms", eight));
        report(name, "200 cars: 1 and 8 threads, and a rerun, agree", a == b && b == c ? "exactly" : "NO");
    }
}
