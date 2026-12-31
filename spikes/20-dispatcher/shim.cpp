// The arena of spike 2 (5,000 boxes, balls and capsules, a rotating sweeper) behind a C
// interface, with either PhysX's own workers or a dispatcher that hands tasks to Rust.
#include <PxPhysicsAPI.h>

#include <cstdint>
#include <cstring>
#include <vector>

using namespace physx;

typedef void (*Submit)(void* context, void* task);
typedef void (*Help)(void* context);

namespace {

constexpr int DYNAMIC = 5000;

struct Errors final : PxErrorCallback {
    void reportError(PxErrorCode::Enum, const char*, const char*, int) override {}
};
PxDefaultAllocator g_allocator;
Errors g_errors;
PxPhysics* g_physics = nullptr;

struct Rust final : PxCpuDispatcher {
    Submit submit = nullptr;
    void* context = nullptr;
    PxU32 workers = 1;
    void submitTask(PxBaseTask& task) override { submit(context, &task); }
    PxU32 getWorkerCount() const override { return workers; }
};

struct World {
    PxDefaultCpuDispatcher* own = nullptr;
    Rust rust;
    PxScene* scene = nullptr;
    std::vector<PxRigidDynamic*> bodies;
    PxRigidDynamic* sweeper = nullptr;
    std::vector<uint8_t> scratch = std::vector<uint8_t>(16 * 1024 * 1024 + 16);
    int tick = 0;
};

PxFilterFlags filter(PxFilterObjectAttributes, PxFilterData, PxFilterObjectAttributes, PxFilterData,
                     PxPairFlags& flags, const void*, PxU32) {
    flags = PxPairFlag::eCONTACT_DEFAULT | PxPairFlag::eDETECT_CCD_CONTACT;
    return PxFilterFlag::eDEFAULT;
}

uint64_t mix(uint64_t i) {
    const uint64_t x = (i + 0x9E3779B97F4A7C15ull) * 0xBF58476D1CE4E5B9ull;
    return x ^ (x >> 31);
}

}  // namespace

// wait: 0 sleeping, 1 yielding (PhysX's own workers). submit non-null: Rust's workers.
extern "C" void* arena_create(int threads, int wait, Submit submit, void* context) {
    if (!g_physics) {
        PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, g_allocator, g_errors);
        g_physics = PxCreatePhysics(PX_PHYSICS_VERSION, *foundation, PxTolerancesScale());
    }
    World* w = new World;
    PxSceneDesc sd(g_physics->getTolerancesScale());
    sd.gravity = PxVec3(0.0f, -9.81f, 0.0f);
    if (submit) {
        w->rust.submit = submit;
        w->rust.context = context;
        w->rust.workers = PxU32(threads);
        sd.cpuDispatcher = &w->rust;
    } else {
        w->own = PxDefaultCpuDispatcherCreate(PxU32(threads), nullptr,
            wait ? PxDefaultCpuDispatcherWaitForWorkMode::eYIELD_THREAD
                 : PxDefaultCpuDispatcherWaitForWorkMode::eWAIT_FOR_WORK, 8192);
        sd.cpuDispatcher = w->own;
    }
    sd.filterShader = filter;
    sd.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM | PxSceneFlag::eENABLE_CCD;
    sd.solverType = PxSolverType::eTGS;
    w->scene = g_physics->createScene(sd);
    PxMaterial* material = g_physics->createMaterial(0.5f, 0.5f, 0.1f);

    auto fixed = [&](PxVec3 at, PxVec3 half) {
        PxRigidStatic* actor = g_physics->createRigidStatic(PxTransform(at));
        PxRigidActorExt::createExclusiveShape(*actor, PxBoxGeometry(half), *material);
        w->scene->addActor(*actor);
    };
    for (int i = 0; i < DYNAMIC; ++i) {
        const int ix = i % 25, iz = i / 25 % 25, iy = i / 625, shape = i % 3;
        const uint64_t h = mix(uint64_t(i));
        const auto jitter = [h](int shift) { return float((h >> shift) % 100) * 0.002f; };
        const PxVec3 at(float(ix) * 2.0f - 24.0f + jitter(0), float(iy) * 1.6f + 2.5f, float(iz) * 2.0f - 24.0f + jitter(8));
        PxRigidDynamic* body = g_physics->createRigidDynamic(PxTransform(at));
        if (shape == 0) {
            PxRigidActorExt::createExclusiveShape(*body, PxBoxGeometry(0.5f, 0.4f, 0.6f), *material);
        } else if (shape == 1) {
            PxRigidActorExt::createExclusiveShape(*body, PxSphereGeometry(0.5f), *material);
        } else {
            PxShape* s = PxRigidActorExt::createExclusiveShape(*body, PxCapsuleGeometry(0.35f, 0.4f), *material);
            s->setLocalPose(PxTransform(PxQuat(PxHalfPi, PxVec3(0.0f, 0.0f, 1.0f))));
        }
        PxRigidBodyExt::updateMassAndInertia(*body, 1000.0f);
        body->setSolverIterationCounts(8, 1);
        body->setMaxDepenetrationVelocity(5.0f);
        body->setSleepThreshold(0.0f);
        w->scene->addActor(*body);
        w->bodies.push_back(body);
    }
    fixed(PxVec3(0, -1, 0), PxVec3(40, 1, 40));
    fixed(PxVec3(-31, 10, 0), PxVec3(1, 10, 40));
    fixed(PxVec3(31, 10, 0), PxVec3(1, 10, 40));
    fixed(PxVec3(0, 10, -31), PxVec3(40, 10, 1));
    fixed(PxVec3(0, 10, 31), PxVec3(40, 10, 1));
    w->sweeper = g_physics->createRigidDynamic(PxTransform(PxVec3(0.0f, 0.9f, 0.0f)));
    PxRigidActorExt::createExclusiveShape(*w->sweeper, PxBoxGeometry(24.0f, 0.8f, 0.5f), *material);
    w->sweeper->setRigidBodyFlag(PxRigidBodyFlag::eKINEMATIC, true);
    w->scene->addActor(*w->sweeper);
    return w;
}

extern "C" void arena_run_task(void* task) {
    PxBaseTask* t = static_cast<PxBaseTask*>(task);
    t->run();
    t->release();
}

// help non-null: the calling thread works on other jobs until the results are there.
extern "C" void arena_step(void* p, Help help) {
    World* w = static_cast<World*>(p);
    const float h = 1.0f / 60.0f;
    if (w->tick && w->tick % 600 == 0) {
        const int group = w->tick / 600 % 7;
        for (int i = group; i < DYNAMIC; i += 7)
            w->bodies[i]->setLinearVelocity(PxVec3(float(i % 5 - 2) * 2.0f, 12.0f, float(i % 3 - 1) * 2.0f));
    }
    PxTransform sweep = w->sweeper->getGlobalPose();
    sweep.q = (PxQuat(0.5f * h, PxVec3(0.0f, 1.0f, 0.0f)) * sweep.q).getNormalized();
    w->sweeper->setKinematicTarget(sweep);
    for (PxRigidDynamic* body : w->bodies) {
        const bool fast = body->getLinearVelocity().magnitudeSquared() > 100.0f;
        const bool on = body->getRigidBodyFlags() & PxRigidBodyFlag::eENABLE_CCD;
        if (fast != on) body->setRigidBodyFlag(PxRigidBodyFlag::eENABLE_CCD, fast);
    }
    void* scratch = reinterpret_cast<void*>((reinterpret_cast<uintptr_t>(w->scratch.data()) + 15) & ~uintptr_t(15));
    w->scene->simulate(h, nullptr, scratch, 16 * 1024 * 1024);
    if (help)
        while (!w->scene->checkResults(false)) help(w->rust.context);
    w->scene->fetchResults(true);
    ++w->tick;
}

extern "C" uint64_t arena_hash(void* p) {
    World* w = static_cast<World*>(p);
    uint64_t hash = 0xcbf29ce484222325ull;
    auto add = [&hash](float f) {
        uint32_t bits;
        std::memcpy(&bits, &f, 4);
        hash = (hash ^ bits) * 0x100000001b3ull;
    };
    for (PxRigidDynamic* body : w->bodies) {
        const PxTransform t = body->getGlobalPose();
        const PxVec3 v = body->getLinearVelocity(), s = body->getAngularVelocity();
        for (float f : {t.p.x, t.p.y, t.p.z, t.q.x, t.q.y, t.q.z, t.q.w, v.x, v.y, v.z, s.x, s.y, s.z}) add(f);
    }
    return hash;
}
