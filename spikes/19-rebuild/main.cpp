// M3-01: PhysX cannot save a running simulation. Is a scene rebuilt from plain data good
// enough as a checkpoint?
//
// A scene of about 2,000 bodies (stacks, hanging chains, welded walls that break, sleeping
// piles, falling debris and a car on four rays) is run to a checkpoint, taken apart into plain
// data, and built again. Measured:
//   - do all scenes rebuilt from one checkpoint match, on 1 and 8 threads;
//   - how long a rebuild takes, and how far a rebuilt run is from the one that went on;
//   - if the running scene itself rebuilds at every checkpoint, does a replay from a
//     checkpoint match it, and what does rebuilding do to stacks and welds.

#include "PxPhysicsAPI.h"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <vector>

using namespace physx;

namespace {

constexpr float STEP = 1.0f / 60.0f;

struct Errors : PxErrorCallback {
    int count = 0;
    void reportError(PxErrorCode::Enum code, const char* message, const char* file, int line) override {
        if (code == PxErrorCode::eDEBUG_INFO) return;
        if (++count <= 10) std::fprintf(stderr, "PhysX %d at %s:%d: %s\n", int(code), file, line, message);
    }
};

PxDefaultAllocator allocator;
Errors errors;
PxPhysics* physics = nullptr;
PxMaterial* material = nullptr;

// ---- The description: what never changes ------------------------------------------------

struct Body {
    PxVec3 half;       // box half size; a sphere when half.y == 0
    PxVec3 start;
    PxVec3 velocity;
    float density;
};

struct Joint {
    int a, b;          // body indices; a == -1 is the world
    PxVec3 at;         // anchor at the start, in the world
    bool weld;         // fixed and breakable; otherwise a ball joint
};

struct Scene {
    std::vector<Body> bodies;
    std::vector<Joint> joints;
    int car = -1;
};

// ---- The state: all that a checkpoint keeps ---------------------------------------------

struct BodyState {
    PxTransform pose;
    PxVec3 linear, angular;
    float wake;
    bool asleep;
};

struct State {
    int tick = 0;
    std::vector<BodyState> bodies;
    std::vector<uint8_t> broken;   // one per joint
};

Scene describe() {
    Scene s;
    auto box = [&](PxVec3 at, PxVec3 half, float density = 500.0f, PxVec3 velocity = PxVec3(0.0f)) {
        s.bodies.push_back({half, at, velocity, density});
        return int(s.bodies.size()) - 1;
    };
    // 40 stacks of 20 boxes.
    for (int k = 0; k < 40; ++k)
        for (int i = 0; i < 20; ++i)
            box(PxVec3(float(k % 8) * 3.0f, 0.5f + float(i) * 1.001f, float(k / 8) * 3.0f), PxVec3(0.5f));
    // 20 chains of 10 hanging from the world, set swinging.
    for (int k = 0; k < 20; ++k) {
        int above = -1;
        const float x = -12.0f - float(k) * 1.5f;
        for (int i = 0; i < 10; ++i) {
            const PxVec3 at(x + 0.6f * float(i + 1), 14.0f, 0.0f);
            const int b = box(at, PxVec3(0.25f, 0.1f, 0.1f));
            s.joints.push_back({above, b, at - PxVec3(0.3f, 0.0f, 0.0f), false});
            above = b;
        }
    }
    // Two welded walls of 12 x 8 bricks.
    for (int wall = 0; wall < 2; ++wall) {
        const float z = 25.0f + float(wall) * 12.0f;
        std::vector<int> id;
        for (int row = 0; row < 8; ++row)
            for (int col = 0; col < 12; ++col) {
                const PxVec3 at(float(col) * 0.8f, 0.2f + float(row) * 0.4f, z);
                id.push_back(box(at, PxVec3(0.4f, 0.2f, 0.2f), 2000.0f));
                const int here = id.back();
                if (col > 0) s.joints.push_back({id[id.size() - 2], here, at - PxVec3(0.4f, 0.0f, 0.0f), true});
                if (row > 0) s.joints.push_back({id[id.size() - 13], here, at - PxVec3(0.0f, 0.2f, 0.0f), true});
                if (row == 0) s.joints.push_back({-1, here, at - PxVec3(0.0f, 0.2f, 0.0f), true});
            }
    }
    // A heavy ball through the first wall at about tick 330, after the checkpoint.
    s.bodies.push_back({PxVec3(0.8f, 0.0f, 0.0f), PxVec3(4.4f, 1.6f, -30.0f), PxVec3(0.0f, 4.5f, 10.0f), 4000.0f});
    // Sleeping piles far away.
    for (int i = 0; i < 500; ++i)
        box(PxVec3(60.0f + float(i % 10) * 1.2f, 0.5f + float(i / 100) * 1.001f, float((i / 10) % 10) * 1.2f),
            PxVec3(0.5f));
    // Debris raining down.
    for (int i = 0; i < 307; ++i) {
        const PxVec3 at(-10.0f - float(i % 17) * 0.9f, 3.0f + float(i / 17) * 1.3f, 20.0f + float((i * 7) % 13));
        if (i % 3 == 0)
            s.bodies.push_back({PxVec3(0.3f, 0.0f, 0.0f), at, PxVec3(0.0f), 500.0f});
        else
            box(at, PxVec3(0.3f, 0.2f + 0.1f * float(i % 4), 0.25f));
    }
    // A car that drives into the stacks.
    s.car = box(PxVec3(-9.0f, 1.0f, 6.0f), PxVec3(2.0f, 0.4f, 0.9f), 300.0f);
    return s;
}

PxFilterFlags filter(PxFilterObjectAttributes, PxFilterData, PxFilterObjectAttributes, PxFilterData,
                     PxPairFlags& flags, const void*, PxU32) {
    flags = PxPairFlag::eCONTACT_DEFAULT | PxPairFlag::eDETECT_CCD_CONTACT;
    return PxFilterFlag::eDEFAULT;
}

// ---- A PhysX scene built from the description and a state --------------------------------

struct World {
    const Scene& design;
    PxScene* scene = nullptr;
    PxRigidStatic* ground = nullptr;
    std::vector<PxRigidDynamic*> bodies;
    std::vector<PxJoint*> joints;
    std::vector<uint8_t> broken;
    std::vector<uint8_t> scratch;
    int tick = 0;

    World(const Scene& d, PxCpuDispatcher* dispatcher, const State* from) : design(d), scratch(16 * 1024 * 1024 + 16) {
        PxSceneDesc desc(physics->getTolerancesScale());
        desc.gravity = PxVec3(0.0f, -9.81f, 0.0f);
        desc.cpuDispatcher = dispatcher;
        desc.filterShader = filter;
        desc.solverType = PxSolverType::eTGS;
        desc.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM | PxSceneFlag::eENABLE_CCD;
        scene = physics->createScene(desc);
        ground = PxCreatePlane(*physics, PxPlane(0.0f, 1.0f, 0.0f, 0.0f), *material);
        scene->addActor(*ground);
        tick = from ? from->tick : 0;
        broken = from ? from->broken : std::vector<uint8_t>(d.joints.size(), 0);

        // Bodies in the order of the description, which stands for StableId order.
        for (size_t i = 0; i < d.bodies.size(); ++i) {
            const Body& b = d.bodies[i];
            const PxTransform pose = from ? from->bodies[i].pose : PxTransform(b.start);
            PxRigidDynamic* body = physics->createRigidDynamic(pose);
            if (b.half.y == 0.0f)
                PxRigidActorExt::createExclusiveShape(*body, PxSphereGeometry(b.half.x), *material);
            else
                PxRigidActorExt::createExclusiveShape(*body, PxBoxGeometry(b.half), *material);
            PxRigidBodyExt::updateMassAndInertia(*body, b.density);
            body->setSolverIterationCounts(8, 1);
            body->setMaxDepenetrationVelocity(5.0f);
            scene->addActor(*body);
            body->setLinearVelocity(from ? from->bodies[i].linear : b.velocity);
            body->setAngularVelocity(from ? from->bodies[i].angular : PxVec3(0.0f));
            bodies.push_back(body);
        }
        for (size_t j = 0; j < d.joints.size(); ++j) {
            const Joint& joint = d.joints[j];
            joints.push_back(nullptr);
            if (broken[j]) continue;
            // Frames come from the design, not from where the bodies are now.
            const PxTransform at(joint.at);
            PxRigidDynamic* a = joint.a < 0 ? nullptr : bodies[joint.a];
            const PxTransform in_a = joint.a < 0 ? at : PxTransform(joint.at - d.bodies[joint.a].start);
            const PxTransform in_b(joint.at - d.bodies[joint.b].start);
            if (joint.weld) {
                PxFixedJoint* weld = PxFixedJointCreate(*physics, a, in_a, bodies[joint.b], in_b);
                weld->setBreakForce(60000.0f, 20000.0f);
                weld->setConstraintFlag(PxConstraintFlag::eCOLLISION_ENABLED, true);
                joints[j] = weld;
            } else {
                joints[j] = PxSphericalJointCreate(*physics, a, in_a, bodies[joint.b], in_b);
            }
        }
        // Last, because creating joints wakes bodies.
        for (size_t i = 0; from && i < bodies.size(); ++i) {
            if (from->bodies[i].asleep)
                bodies[i]->putToSleep();
            else
                bodies[i]->setWakeCounter(from->bodies[i].wake);
        }
        // The sleeping piles start asleep.
        if (!from)
            for (size_t i = 0; i < bodies.size(); ++i)
                if (d.bodies[i].start.x >= 60.0f) bodies[i]->putToSleep();
    }

    ~World() {
        for (PxJoint* j : joints)
            if (j) j->release();
        for (PxRigidDynamic* b : bodies) b->release();
        ground->release();
        scene->release();
    }

    // Four suspension rays and a drive force: forces from the state alone, so nothing of the
    // car has to be saved but its body.
    void drive() {
        PxRigidDynamic* car = bodies[design.car];
        const PxTransform pose = car->getGlobalPose();
        const PxVec3 down = pose.q.rotate(PxVec3(0.0f, -1.0f, 0.0f));
        const PxVec3 forward = pose.q.rotate(PxVec3(1.0f, 0.0f, 0.0f));
        for (int w = 0; w < 4; ++w) {
            const PxVec3 local((w < 2 ? 1.6f : -1.6f), -0.41f, (w % 2 ? 0.8f : -0.8f));
            const PxVec3 from = pose.transform(local);
            PxRaycastBuffer hit;
            if (!scene->raycast(from, down, 0.7f, hit) || !hit.hasBlock) continue;
            const float squeeze = 0.7f - hit.block.distance;
            const PxVec3 velocity = PxRigidBodyExt::getVelocityAtPos(*car, from);
            const float push = 30000.0f * squeeze + 3000.0f * velocity.dot(down);
            if (push > 0.0f) PxRigidBodyExt::addForceAtPos(*car, -down * push, from);
            if (w >= 2 && car->getLinearVelocity().dot(forward) < 8.0f)
                PxRigidBodyExt::addForceAtPos(*car, forward * 3000.0f, from);
        }
    }

    void step() {
        if (tick >= 100 && tick < 700) drive();
        for (PxRigidDynamic* body : bodies) {
            const bool fast = body->getLinearVelocity().magnitudeSquared() > 100.0f;
            const bool on = body->getRigidBodyFlags() & PxRigidBodyFlag::eENABLE_CCD;
            if (fast != on) body->setRigidBodyFlag(PxRigidBodyFlag::eENABLE_CCD, fast);
        }
        void* aligned = reinterpret_cast<void*>((reinterpret_cast<uintptr_t>(scratch.data()) + 15) & ~uintptr_t(15));
        scene->simulate(STEP, nullptr, aligned, 16 * 1024 * 1024);
        scene->fetchResults(true);
        for (size_t j = 0; j < joints.size(); ++j)
            if (joints[j] && (joints[j]->getConstraintFlags() & PxConstraintFlag::eBROKEN)) broken[j] = 1;
        ++tick;
    }

    State save() const {
        State s;
        s.tick = tick;
        s.broken = broken;
        for (PxRigidDynamic* b : bodies) {
            const bool asleep = b->isSleeping();
            s.bodies.push_back({b->getGlobalPose(), b->getLinearVelocity(), b->getAngularVelocity(),
                                asleep ? 0.0f : b->getWakeCounter(), asleep});
        }
        return s;
    }

    uint64_t hash() const {
        uint64_t h = 0xcbf29ce484222325ull;
        auto add = [&h](const void* data, size_t bytes) {
            const uint8_t* p = static_cast<const uint8_t*>(data);
            for (size_t i = 0; i < bytes; ++i) h = (h ^ p[i]) * 0x100000001b3ull;
        };
        for (PxRigidDynamic* b : bodies) {
            const PxTransform t = b->getGlobalPose();
            const PxVec3 v = b->getLinearVelocity(), w = b->getAngularVelocity();
            add(&t.p, sizeof t.p);
            add(&t.q, sizeof t.q);
            add(&v, sizeof v);
            add(&w, sizeof w);
        }
        add(broken.data(), broken.size());
        return h;
    }

    int broken_count() const { return int(std::count(broken.begin(), broken.end(), 1)); }
    int asleep_count() const {
        int n = 0;
        for (PxRigidDynamic* b : bodies) n += b->isSleeping() ? 1 : 0;
        return n;
    }
    // The lowest top box of the 40 stacks, and how far the worst one has moved sideways.
    void stacks(float& lowest, float& sideways) const {
        lowest = 1e9f;
        sideways = 0.0f;
        for (int k = 0; k < 40; ++k) {
            if (k % 8 == 0) continue;  // the car drives into the first column
            const PxVec3 p = bodies[k * 20 + 19]->getGlobalPose().p;
            const PxVec3 start = design.bodies[k * 20 + 19].start;
            lowest = std::min(lowest, p.y);
            sideways = std::max(sideways, std::hypot(p.x - start.x, p.z - start.z));
        }
    }
};

double now_ms() {
    return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

// How far the bodies of two runs are apart: the largest, and the 99th percentile.
void apart(const State& a, const State& b, float& worst, float& p99) {
    std::vector<float> d;
    for (size_t i = 0; i < a.bodies.size(); ++i) d.push_back((a.bodies[i].pose.p - b.bodies[i].pose.p).magnitude());
    std::sort(d.begin(), d.end());
    worst = d.back();
    p99 = d[d.size() * 99 / 100];
}

constexpr int CHECKPOINT = 300;
constexpr int AFTER = 600;

}  // namespace

int main() {
    PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, allocator, errors);
    physics = PxCreatePhysics(PX_PHYSICS_VERSION, *foundation, PxTolerancesScale());
    PxInitExtensions(*physics, nullptr);
    material = physics->createMaterial(0.6f, 0.6f, 0.0f);
    PxDefaultCpuDispatcher* one = PxDefaultCpuDispatcherCreate(0);
    PxDefaultCpuDispatcher* eight = PxDefaultCpuDispatcherCreate(8);
    const Scene design = describe();
    std::printf("bodies %zu, joints %zu\n", design.bodies.size(), design.joints.size());

    // The original run, without any rebuild.
    State checkpoint;
    std::vector<State> went_on(AFTER + 1);
    {
        World world(design, eight, nullptr);
        for (int i = 0; i < CHECKPOINT; ++i) world.step();
        checkpoint = world.save();
        float low, side;
        world.stacks(low, side);
        std::printf("at the checkpoint (tick %d): asleep %d, welds broken %d, lowest stack top %.3f m\n", world.tick,
                    world.asleep_count(), world.broken_count(), low);
        for (int i = 1; i <= AFTER; ++i) {
            world.step();
            went_on[i] = world.save();
        }
        std::printf("original, never rebuilt: welds broken at the end %d\n", world.broken_count());
    }

    // 20 scenes rebuilt from the one checkpoint, half on 1 thread and half on 8.
    std::vector<uint64_t> first;
    std::vector<double> build_ms, save_ms;
    int differing_runs = 0;
    for (int run = 0; run < 20; ++run) {
        const double began = now_ms();
        World* world = new World(design, run % 2 ? eight : one, &checkpoint);
        build_ms.push_back(now_ms() - began);
        {
            const double s = now_ms();
            const State again = world->save();
            save_ms.push_back(now_ms() - s);
        }
        bool differs = false;
        for (int i = 0; i < AFTER; ++i) {
            world->step();
            const uint64_t h = world->hash();
            if (run == 0)
                first.push_back(h);
            else if (first[i] != h && !differs) {
                differs = true;
                std::printf("  run %d differs from run 0 at tick %d after the checkpoint\n", run, i + 1);
            }
            if (run == 0) {
                for (int at : {1, 10, 60, 600})
                    if (i + 1 == at) {
                        float worst, p99;
                        apart(world->save(), went_on[at], worst, p99);
                        std::printf("rebuilt against gone on, %3d ticks later: worst %.3f m, 99%% %.3f m\n", at, worst, p99);
                    }
            }
        }
        differing_runs += differs;
        if (run == 0) std::printf("rebuilt run: welds broken at the end %d, last hash %016llx\n", world->broken_count(),
                                  static_cast<unsigned long long>(first.back()));
        delete world;
    }
    std::printf("20 rebuilds on 1 and 8 threads, %d ticks each: %d differ\n", AFTER, differing_runs);
    std::sort(build_ms.begin(), build_ms.end());
    std::sort(save_ms.begin(), save_ms.end());
    std::printf("rebuild: median %.2f ms, slowest %.2f ms; reading the state: median %.2f ms\n", build_ms[10],
                build_ms.back(), save_ms[10]);

    // The running scene rebuilds itself at every checkpoint.
    for (int every : {0, 60, 300}) {
        World* world = new World(design, eight, nullptr);
        State kept;
        std::vector<uint64_t> trace;
        int rebuilds = 0;
        for (int tick = 0; tick < 1800; ++tick) {
            if (every && tick && tick % every == 0) {
                const State s = world->save();
                if (tick == 600) kept = s;
                delete world;
                world = new World(design, eight, &s);
                ++rebuilds;
            }
            world->step();
            trace.push_back(world->hash());
        }
        float low, side;
        world->stacks(low, side);
        std::printf("rebuild every %3d ticks (%2d times), 1800 ticks: lowest stack top %.3f m, worst top moved %.3f m, "
                    "welds broken %d, asleep %d\n",
                    every, rebuilds, low, side, world->broken_count(), world->asleep_count());
        delete world;
        if (every) {
            // Replay from the checkpoint at tick 600, on the other thread count.
            World* replay = new World(design, one, &kept);
            int differs_at = 0;
            for (int tick = 600; tick < 1800 && !differs_at; ++tick) {
                if (tick != 600 && tick % every == 0) {
                    const State s = replay->save();
                    delete replay;
                    replay = new World(design, one, &s);
                }
                replay->step();
                if (replay->hash() != trace[tick]) differs_at = tick + 1;
            }
            std::printf("  replay of the run from its checkpoint at tick 600: %s %d\n",
                        differs_at ? "differs at tick" : "the same for ticks", differs_at ? differs_at : 1200);
            delete replay;
        }
    }

    std::printf("PhysX errors: %d\n", errors.count);
    return 0;
}
