// Does "restore the server's state and simulate the last frames again" work with PhysX,
// which cannot save its contact caches?
//
// Two PhysX worlds in one process. Two players push boxes about. The client knows its own
// input at once, hears the other player's late, and guesses it until then. Snapshots from
// the server arrive late and some are lost. Simplified: the server is assumed to have the
// client's input for a tick by the time it simulates that tick.
#include <PxPhysicsAPI.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <vector>

using namespace physx;

static PxDefaultAllocator allocator;
static PxDefaultErrorCallback errors;
static PxPhysics* physics;
static PxDefaultCpuDispatcher* dispatcher;
static PxMaterial* material;

struct State { PxVec3 p; PxQuat q; PxVec3 v, w; bool asleep; };
struct Input { float x, z; };

struct World {
    PxScene* scene;
    std::vector<PxRigidDynamic*> bodies;  // 0 and 1 are the players

    explicit World(int stacks) {
        PxSceneDesc sd(physics->getTolerancesScale());
        sd.gravity = PxVec3(0, -9.81f, 0);
        sd.cpuDispatcher = dispatcher;
        sd.filterShader = PxDefaultSimulationFilterShader;
        sd.solverType = PxSolverType::eTGS;
        sd.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM;
        scene = physics->createScene(sd);
        scene->addActor(*PxCreatePlane(*physics, PxPlane(0, 1, 0, 0), *material));
        add(PxVec3(-8, 0.6f, 0), PxVec3(1.0f, 0.5f, 1.0f), 200.0f);
        add(PxVec3(8, 0.6f, 0), PxVec3(1.0f, 0.5f, 1.0f), 200.0f);
        const int side = int(std::ceil(std::sqrt(float(stacks))));
        for (int s = 0; s < stacks; ++s)
            for (int k = 0; k < 5; ++k)
                add(PxVec3((s % side - side / 2) * 2.5f, 0.4f + k * 0.81f, (s / side - side / 2) * 2.5f + 1.2f), PxVec3(0.4f), 50.0f);
    }
    ~World() { scene->release(); }

    void add(PxVec3 at, PxVec3 half, float density) {
        PxRigidDynamic* b = PxCreateDynamic(*physics, PxTransform(at), PxBoxGeometry(half), *material, density);
        b->setSolverIterationCounts(8, 1);
        b->setMaxDepenetrationVelocity(5.0f);
        scene->addActor(*b);
        bodies.push_back(b);
    }

    void step(Input a, Input b) {
        const Input in[2] = {a, b};
        for (int i = 0; i < 2; ++i) {
            PxVec3 v = bodies[i]->getLinearVelocity();
            bodies[i]->setLinearVelocity(PxVec3(in[i].x * 6.0f, v.y, in[i].z * 6.0f));
        }
        scene->simulate(1.0f / 60.0f);
        scene->fetchResults(true);
    }

    void save(std::vector<State>& out) const {
        out.resize(bodies.size());
        for (size_t i = 0; i < bodies.size(); ++i) {
            const PxRigidDynamic* b = bodies[i];
            const PxTransform t = b->getGlobalPose();
            out[i] = {t.p, t.q, b->getLinearVelocity(), b->getAngularVelocity(), b->isSleeping()};
        }
    }

    void restore(const std::vector<State>& in) {
        for (size_t i = 0; i < bodies.size(); ++i) {
            PxRigidDynamic* b = bodies[i];
            const State& s = in[i];
            b->setGlobalPose(PxTransform(s.p, s.q.getNormalized()));
            b->setLinearVelocity(s.v);
            b->setAngularVelocity(s.w);
            if (s.asleep) b->putToSleep();
            else b->wakeUp();
        }
    }
};

// What would go over the wire: 1 mm positions, 16-bit rotations, 1 cm/s velocities.
static State coarse(State s) {
    auto r = [](float v, float step) { return std::round(v / step) * step; };
    for (int k = 0; k < 3; ++k) {
        s.p[k] = r(s.p[k], 0.001f);
        s.v[k] = r(s.v[k], 0.01f);
        s.w[k] = r(s.w[k], 0.01f);
    }
    s.q = PxQuat(r(s.q.x, 1 / 32767.f), r(s.q.y, 1 / 32767.f), r(s.q.z, 1 / 32767.f), r(s.q.w, 1 / 32767.f)).getNormalized();
    return s;
}

static uint32_t random_state = 12345;
static float unit() {
    random_state = random_state * 1664525u + 1013904223u;
    return float(random_state >> 8) / float(1 << 24);
}

static std::vector<Input> script(int ticks, float start) {
    std::vector<Input> out;
    float angle = start;
    int until = 0;
    for (int t = 0; t < ticks; ++t) {
        if (t >= until) {
            angle += (unit() - 0.5f) * 3.0f;
            until = t + 20 + int(unit() * 40);
        }
        // Keep turning back towards the middle, where the boxes are.
        out.push_back({std::cos(angle), std::sin(angle)});
        if (t % 240 == 239) angle += 3.14159f;
    }
    return out;
}

static double percentile(std::vector<double>& v, double p) {
    if (v.empty()) return 0;
    std::sort(v.begin(), v.end());
    return v[size_t(double(v.size() - 1) * p)];
}

struct Mode { const char* name; bool correct, knows_other, always, quantised; };

static void run(int stacks, int latency, float loss, Mode mode) {
    constexpr int TICKS = 1200, EVERY = 3;
    random_state = 12345;
    const std::vector<Input> a = script(TICKS, 0.2f), b = script(TICKS, 2.9f);

    std::vector<std::vector<State>> truth(TICKS);
    double awake = 0, step_ms = 0;
    {
        World server(stacks);
        for (int t = 0; t < TICKS; ++t) {
            const auto begin = std::chrono::steady_clock::now();
            server.step(a[t], b[t]);
            step_ms += std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - begin).count();
            server.save(truth[t]);
            for (const State& s : truth[t]) awake += !s.asleep;
        }
    }

    std::vector<char> arrives(TICKS, 0);
    for (int t = 0; t < TICKS; t += EVERY) arrives[t] = unit() >= loss;

    World client(stacks);
    std::vector<std::vector<State>> history(TICKS);
    std::vector<double> worst, own, other, pop, cost;
    int corrections = 0;
    auto guess = [&](int tick, int known) { return mode.knows_other ? b[tick] : b[std::max(0, std::min(tick, known))]; };
    for (int t = 0; t < TICKS; ++t) {
        client.step(a[t], guess(t, t - latency));
        client.save(history[t]);
        const int s = t - latency;
        if (mode.correct && s >= 0 && arrives[s]) {
            std::vector<State> snapshot = truth[s];
            if (mode.quantised)
                for (State& x : snapshot) x = coarse(x);
            float off = 0;
            for (size_t i = 0; i < snapshot.size(); ++i) off = std::max(off, (snapshot[i].p - history[s][i].p).magnitude());
            if (mode.always || off > 0.02f) {
                const std::vector<State> shown = history[t];
                const auto begin = std::chrono::steady_clock::now();
                client.restore(snapshot);
                history[s] = snapshot;
                for (int k = s + 1; k <= t; ++k) {
                    client.step(a[k], guess(k, s));
                    client.save(history[k]);
                }
                cost.push_back(std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - begin).count());
                float jump = 0;
                for (size_t i = 0; i < shown.size(); ++i) jump = std::max(jump, (history[t][i].p - shown[i].p).magnitude());
                pop.push_back(jump);
                ++corrections;
            }
        }
        float m = 0;
        for (size_t i = 0; i < history[t].size(); ++i) m = std::max(m, (history[t][i].p - truth[t][i].p).magnitude());
        worst.push_back(m);
        own.push_back((history[t][0].p - truth[t][0].p).magnitude());
        other.push_back((history[t][1].p - truth[t][1].p).magnitude());
    }
    const double mean_awake = awake / TICKS;
    std::printf("boxes=%-4d delay=%3dms loss=%2.0f%% %-22s worst_body_m p50=%.3f p99=%.3f | own_m p99=%.3f other_m p99=%.3f | "
                "corrections=%3d jump_m p50=%.3f p99=%.3f | resim_ms p50=%.2f p99=%.2f | step_ms=%.2f awake=%.0f kB/s=%.0f\n",
                stacks * 5, latency * 1000 / 60, loss * 100, mode.name, percentile(worst, 0.5), percentile(worst, 0.99),
                percentile(own, 0.99), percentile(other, 0.99), corrections, percentile(pop, 0.5), percentile(pop, 0.99),
                percentile(cost, 0.5), percentile(cost, 0.99), step_ms / TICKS, mean_awake, mean_awake * 22 * (60 / EVERY) / 1024);
}

int main() {
    PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, allocator, errors);
    physics = PxCreatePhysics(PX_PHYSICS_VERSION, *foundation, PxTolerancesScale(), true);
    dispatcher = PxDefaultCpuDispatcherCreate(8, nullptr, PxDefaultCpuDispatcherWaitForWorkMode::eWAIT_FOR_WORK);
    material = physics->createMaterial(0.6f, 0.6f, 0.0f);
    std::setvbuf(stdout, nullptr, _IONBF, 0);

    const Mode none{"no_correction", false, false, false, false};
    const Mode exact{"restore_and_replay", true, false, false, false};
    const Mode wire{"replay_wire_precision", true, false, false, true};
    const Mode perfect{"perfect_input_restore", true, true, true, false};
    const Mode oracle{"perfect_input_no_fix", false, true, false, false};

    run(60, 6, 0.0f, oracle);   // the two worlds must agree exactly
    run(60, 6, 0.0f, perfect);  // what restoring alone costs
    run(60, 6, 0.0f, none);
    for (int latency : {3, 6, 12})
        for (float loss : {0.0f, 0.1f}) run(60, latency, loss, exact);
    run(60, 6, 0.1f, wire);
    run(300, 6, 0.1f, wire);
}
