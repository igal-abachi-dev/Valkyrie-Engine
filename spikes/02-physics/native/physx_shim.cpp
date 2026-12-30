// PhysX 5 (CPU only) behind the same interface as the other engines.
// Knobs: PHYSX_SOLVER=tgs, PHYSX_POS=n, PHYSX_VEL=n, PHYSX_STEPS=n, PHYSX_CCD=fast
// (continuous collision only for bodies above 10 m/s, the same rule as the Jolt wrapper).
#include <PxPhysicsAPI.h>

#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <vector>

#include "shim.h"

using namespace physx;

namespace {
constexpr float FAST = 10.0f;  // m/s

std::atomic<int> g_errors{0};

struct Errors final : PxErrorCallback {
    void reportError(PxErrorCode::Enum code, const char* message, const char* file, int line) override {
        if (code == PxErrorCode::eDEBUG_INFO) return;
        if (g_errors.fetch_add(1) < 5) std::fprintf(stderr, "physx %d: %s (%s:%d)\n", int(code), message, file, line);
    }
};

PxDefaultAllocator g_allocator;
Errors g_error_callback;
PxPhysics* g_physics = nullptr;

void init() {
    static std::once_flag once;
    std::call_once(once, [] {
        PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, g_allocator, g_error_callback);
        g_physics = PxCreatePhysics(PX_PHYSICS_VERSION, *foundation, PxTolerancesScale());
        PxInitExtensions(*g_physics, nullptr);
    });
}

PxFilterFlags filter(PxFilterObjectAttributes, PxFilterData, PxFilterObjectAttributes, PxFilterData, PxPairFlags& flags, const void*, PxU32) {
    flags = PxPairFlag::eCONTACT_DEFAULT | PxPairFlag::eDETECT_CCD_CONTACT;
    return PxFilterFlag::eDEFAULT;
}

struct Kinematic {
    PxRigidDynamic* body;
    PxVec3 velocity, spin;
};

struct World {
    PxDefaultCpuDispatcher* dispatcher = nullptr;
    PxScene* scene = nullptr;
    PxMaterial* material = nullptr;
    std::vector<PxRigidActor*> bodies;
    std::vector<Kinematic> kinematics;
    std::vector<PxFixedJoint*> welds;
    std::vector<uint8_t> scratch = std::vector<uint8_t>(16 * 1024 * 1024 + 16);
    int steps = 1;
    bool ccd_fast = false;
};

int knob(const char* name, int fallback) {
    const char* v = std::getenv(name);
    return v ? std::atoi(v) : fallback;
}
}  // namespace

extern "C" void physx_state(void* p, float* out);

extern "C" void* physx_create(const BodyDesc* descs, int count, const Params* params, int threads) {
    init();
    World* w = new World;
    const char* solver = std::getenv("PHYSX_SOLVER");
    const char* ccd = std::getenv("PHYSX_CCD");
    w->ccd_fast = ccd && std::strcmp(ccd, "fast") == 0;
    w->steps = knob("PHYSX_STEPS", 1);
    // PHYSX_WAIT=yield|spin changes what idle workers do (default: sleep until there is work).
    const char* wait = std::getenv("PHYSX_WAIT");
    const auto mode = wait && std::strcmp(wait, "yield") == 0 ? PxDefaultCpuDispatcherWaitForWorkMode::eYIELD_THREAD
                    : wait && std::strcmp(wait, "spin") == 0 ? PxDefaultCpuDispatcherWaitForWorkMode::eYIELD_PROCESSOR
                    : PxDefaultCpuDispatcherWaitForWorkMode::eWAIT_FOR_WORK;
    w->dispatcher = PxDefaultCpuDispatcherCreate(threads > 1 ? PxU32(threads) : 0, nullptr, mode, 8192);

    PxSceneDesc sd(g_physics->getTolerancesScale());
    sd.gravity = PxVec3(params->gravity[0], params->gravity[1], params->gravity[2]);
    sd.cpuDispatcher = w->dispatcher;
    sd.filterShader = filter;
    sd.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM;
    if (w->ccd_fast) sd.flags |= PxSceneFlag::eENABLE_CCD;
    if (solver && std::strcmp(solver, "tgs") == 0) sd.solverType = PxSolverType::eTGS;
    // Switches under test against the bounce off welded structures (spike 13).
    if (knob("PHYSX_GRAVITY_EVERY", 0)) sd.flags |= PxSceneFlag::eENABLE_EXTERNAL_FORCES_EVERY_ITERATION_TGS;
    if (knob("PHYSX_STABILIZE", 0)) sd.flags |= PxSceneFlag::eENABLE_STABILIZATION;
    if (const char* v = std::getenv("PHYSX_BOUNCE_THRESHOLD")) sd.bounceThresholdVelocity = float(std::atof(v));
    w->scene = g_physics->createScene(sd);
    w->material = g_physics->createMaterial(params->friction, params->friction, params->restitution);

    const PxU32 positions = PxU32(knob("PHYSX_POS", 4)), velocities = PxU32(knob("PHYSX_VEL", 1));
    for (int i = 0; i < count; ++i) {
        const BodyDesc& d = descs[i];
        const PxTransform pose(PxVec3(d.pos[0], d.pos[1], d.pos[2]));
        PxRigidActor* actor = d.motion == 0 ? static_cast<PxRigidActor*>(g_physics->createRigidStatic(pose))
                                            : static_cast<PxRigidActor*>(g_physics->createRigidDynamic(pose));
        PxShape* shape = nullptr;
        if (d.shape == 0)
            shape = PxRigidActorExt::createExclusiveShape(*actor, PxBoxGeometry(d.half[0], d.half[1], d.half[2]), *w->material);
        else if (d.shape == 1)
            shape = PxRigidActorExt::createExclusiveShape(*actor, PxSphereGeometry(d.half[0]), *w->material);
        else {
            shape = PxRigidActorExt::createExclusiveShape(*actor, PxCapsuleGeometry(d.half[0], d.half[1]), *w->material);
            shape->setLocalPose(PxTransform(PxQuat(PxHalfPi, PxVec3(0, 0, 1))));  // PhysX capsules lie along x
        }
        if (d.motion != 0) {
            PxRigidDynamic* body = static_cast<PxRigidDynamic*>(actor);
            PxRigidBodyExt::updateMassAndInertia(*body, 1000.0f);
            body->setSolverIterationCounts(positions, velocities);
            // PHYSX_MAXDEPEN=m/s caps how fast overlapping bodies are pushed apart.
            if (const char* v = std::getenv("PHYSX_MAXDEPEN")) body->setMaxDepenetrationVelocity(float(std::atof(v)));
            body->setLinearDamping(0.0f);
            body->setAngularDamping(0.0f);
            if (!std::getenv("PHYSICS_SLEEP")) body->setSleepThreshold(0.0f);
            if (params->gyro != 0) body->setRigidBodyFlag(PxRigidBodyFlag::eENABLE_GYROSCOPIC_FORCES, true);
            if (d.motion == 1) body->setRigidBodyFlag(PxRigidBodyFlag::eKINEMATIC, true);
        }
        w->scene->addActor(*actor);
        if (d.motion == 1)
            w->kinematics.push_back({static_cast<PxRigidDynamic*>(actor), PxVec3(d.vel[0], d.vel[1], d.vel[2]),
                                     PxVec3(d.angvel[0], d.angvel[1], d.angvel[2])});
        else if (d.motion == 2) {
            PxRigidDynamic* body = static_cast<PxRigidDynamic*>(actor);
            body->setLinearVelocity(PxVec3(d.vel[0], d.vel[1], d.vel[2]));
            body->setAngularVelocity(PxVec3(d.angvel[0], d.angvel[1], d.angvel[2]));
        }
        if (d.pinned) {
            const PxVec3 pin(d.pin[0], d.pin[1], d.pin[2]);
            PxSphericalJointCreate(*g_physics, nullptr, PxTransform(pin), actor, PxTransform(pin - pose.p));
        }
        w->bodies.push_back(actor);
    }
    return w;
}

extern "C" void physx_step(void* p, float dt) {
    World* w = static_cast<World*>(p);
    const float h = dt / float(w->steps);
    void* scratch = reinterpret_cast<void*>((reinterpret_cast<uintptr_t>(w->scratch.data()) + 15) & ~uintptr_t(15));
    for (int step = 0; step < w->steps; ++step) {
        for (const Kinematic& k : w->kinematics) {
            if (k.velocity.isZero() && k.spin.isZero()) continue;  // held still: no target needed
            PxTransform t = k.body->getGlobalPose();
            t.p += k.velocity * h;
            const float speed = k.spin.magnitude();
            if (speed > 0.0f) t.q = (PxQuat(speed * h, k.spin / speed) * t.q).getNormalized();
            k.body->setKinematicTarget(t);
        }
        if (w->ccd_fast)
            for (PxRigidActor* a : w->bodies) {
                PxRigidDynamic* body = a->is<PxRigidDynamic>();
                if (!body || (body->getRigidBodyFlags() & PxRigidBodyFlag::eKINEMATIC)) continue;
                const bool fast = body->getLinearVelocity().magnitudeSquared() > FAST * FAST;
                const bool on = body->getRigidBodyFlags() & PxRigidBodyFlag::eENABLE_CCD;
                if (fast != on) body->setRigidBodyFlag(PxRigidBodyFlag::eENABLE_CCD, fast);
            }
        w->scene->simulate(h, nullptr, scratch, 16 * 1024 * 1024);
        w->scene->fetchResults(true);
    }
}

extern "C" void physx_state(void* p, float* out) {
    World* w = static_cast<World*>(p);
    for (PxRigidActor* a : w->bodies) {
        const PxTransform t = a->getGlobalPose();
        PxVec3 v(0.0f), s(0.0f);
        if (PxRigidDynamic* body = a->is<PxRigidDynamic>()) {
            v = body->getLinearVelocity();
            s = body->getAngularVelocity();
        }
        const float state[13] = {t.p.x, t.p.y, t.p.z, t.q.x, t.q.y, t.q.z, t.q.w, v.x, v.y, v.z, s.x, s.y, s.z};
        std::memcpy(out, state, sizeof state);
        out += 13;
    }
}

// PhysX has no call that saves the running simulation, so this is all that can be saved:
// each body's pose and velocity. Contacts and solver history are not included.
extern "C" int physx_save(void* p, uint8_t* out, int capacity) {
    World* w = static_cast<World*>(p);
    const int size = int(w->bodies.size() * 13 * sizeof(float));
    if (out && capacity >= size) physx_state(p, reinterpret_cast<float*>(out));
    return size;
}

extern "C" void physx_restore(void* p, const uint8_t* data) {
    World* w = static_cast<World*>(p);
    const float* s = reinterpret_cast<const float*>(data);
    for (PxRigidActor* a : w->bodies) {
        if (PxRigidDynamic* body = a->is<PxRigidDynamic>()) {
            body->setGlobalPose(PxTransform(PxVec3(s[0], s[1], s[2]), PxQuat(s[3], s[4], s[5], s[6])));
            if (!(body->getRigidBodyFlags() & PxRigidBodyFlag::eKINEMATIC)) {
                body->setLinearVelocity(PxVec3(s[7], s[8], s[9]));
                body->setAngularVelocity(PxVec3(s[10], s[11], s[12]));
            }
        }
        s += 13;
    }
}

extern "C" void physx_set_velocity(void* p, int body, float x, float y, float z) {
    World* w = static_cast<World*>(p);
    if (PxRigidDynamic* b = w->bodies[body]->is<PxRigidDynamic>()) b->setLinearVelocity(PxVec3(x, y, z));
}

extern "C" void physx_weld(void* p, int a, int b) {
    World* w = static_cast<World*>(p);
    const PxVec3 half = (w->bodies[b]->getGlobalPose().p - w->bodies[a]->getGlobalPose().p) * 0.5f;
    PxFixedJoint* joint = PxFixedJointCreate(*g_physics, w->bodies[a], PxTransform(half), w->bodies[b], PxTransform(-half));
    // Welded bricks still touch each other, as in Jolt and Rapier (PhysX turns this off by default).
    // PHYSX_WELD_CONTACT=0 turns that contact off again.
    joint->setConstraintFlag(PxConstraintFlag::eCOLLISION_ENABLED, knob("PHYSX_WELD_CONTACT", 1) != 0);
    w->welds.push_back(joint);
}

extern "C" int physx_break_welds(void* p, float max_force) {
    World* w = static_cast<World*>(p);
    int broken = 0;
    for (PxFixedJoint*& j : w->welds) {
        if (!j) continue;
        PxVec3 linear, angular;
        j->getConstraint()->getForce(linear, angular);
        if (linear.magnitude() <= max_force) continue;
        PxRigidActor *a, *b;
        j->getActors(a, b);
        j->release();
        j = nullptr;
        for (PxRigidActor* actor : {a, b})
            if (PxRigidDynamic* body = actor ? actor->is<PxRigidDynamic>() : nullptr) body->wakeUp();
        ++broken;
    }
    return broken;
}

extern "C" void physx_link(void* p, int a, int b, float x, float y, float z) {
    World* w = static_cast<World*>(p);
    const PxVec3 at(x, y, z);
    PxSphericalJointCreate(*g_physics, w->bodies[a], PxTransform(at - w->bodies[a]->getGlobalPose().p), w->bodies[b],
                           PxTransform(at - w->bodies[b]->getGlobalPose().p));
}

extern "C" void physx_release(void* p, int body) {
    World* w = static_cast<World*>(p);
    PxRigidDynamic* b = w->bodies[body]->is<PxRigidDynamic>();
    if (!b || !(b->getRigidBodyFlags() & PxRigidBodyFlag::eKINEMATIC)) return;
    for (size_t i = 0; i < w->kinematics.size(); ++i)
        if (w->kinematics[i].body == b) {
            w->kinematics.erase(w->kinematics.begin() + i);
            break;
        }
    b->setRigidBodyFlag(PxRigidBodyFlag::eKINEMATIC, false);
    b->wakeUp();
}

extern "C" int physx_awake(void* p) {
    World* w = static_cast<World*>(p);
    int n = 0;
    for (PxRigidActor* a : w->bodies)
        if (PxRigidDynamic* b = a->is<PxRigidDynamic>())
            n += !(b->getRigidBodyFlags() & PxRigidBodyFlag::eKINEMATIC) && !b->isSleeping();
    return n;
}

extern "C" int physx_errors(void*) { return g_errors.load(); }

extern "C" void physx_destroy(void* p) {
    World* w = static_cast<World*>(p);
    w->scene->release();  // the few actors and joints left are reclaimed with the process
    w->dispatcher->release();
    delete w;
}
