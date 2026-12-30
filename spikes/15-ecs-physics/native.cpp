// Just enough PhysX to measure getting state out of it, with the agreed settings.
#include <PxPhysicsAPI.h>
#include <cstdint>
#include <vector>
using namespace physx;

struct State { float position[3], rotation[4], velocity[3]; uint32_t id; };

static PxDefaultAllocator allocator;
static PxDefaultErrorCallback errors;
static PxPhysics* physics;
static PxScene* scene;
static PxMaterial* material;
static std::vector<PxRigidDynamic*> bodies;

extern "C" void ep_create(int threads) {
    PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, allocator, errors);
    physics = PxCreatePhysics(PX_PHYSICS_VERSION, *foundation, PxTolerancesScale(), true);
    PxSceneDesc sd(physics->getTolerancesScale());
    sd.gravity = PxVec3(0, -9.81f, 0);
    sd.cpuDispatcher = PxDefaultCpuDispatcherCreate(threads, nullptr, PxDefaultCpuDispatcherWaitForWorkMode::eWAIT_FOR_WORK);
    sd.filterShader = PxDefaultSimulationFilterShader;
    sd.solverType = PxSolverType::eTGS;
    sd.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM | PxSceneFlag::eENABLE_ACTIVE_ACTORS;
    scene = physics->createScene(sd);
    material = physics->createMaterial(0.6f, 0.6f, 0.0f);
    scene->addActor(*PxCreatePlane(*physics, PxPlane(0, 1, 0, 0), *material));
}

extern "C" void ep_add(float x, float y, float z, int kinematic) {
    PxRigidDynamic* b = PxCreateDynamic(*physics, PxTransform(PxVec3(x, y, z)), PxBoxGeometry(0.5f, 0.5f, 0.5f), *material, 100.0f);
    b->setSolverIterationCounts(8, 1);
    if (kinematic) b->setRigidBodyFlag(PxRigidBodyFlag::eKINEMATIC, true);
    b->userData = reinterpret_cast<void*>(uintptr_t(bodies.size()));
    scene->addActor(*b);
    bodies.push_back(b);
}

extern "C" void ep_step(float dt) {
    scene->simulate(dt);
    scene->fetchResults(true);
}

static inline void read(const PxRigidDynamic* b, State& s) {
    const PxTransform t = b->getGlobalPose();
    const PxVec3 v = b->getLinearVelocity();
    s = {{t.p.x, t.p.y, t.p.z}, {t.q.x, t.q.y, t.q.z, t.q.w}, {v.x, v.y, v.z}, uint32_t(reinterpret_cast<uintptr_t>(b->userData))};
}

// One call per body.
extern "C" void ep_get_one(uint32_t id, State* out) { read(bodies[id], *out); }

// Every body in one call.
extern "C" void ep_get_all(State* out) {
    for (size_t i = 0; i < bodies.size(); ++i) read(bodies[i], out[i]);
}

// Only the bodies PhysX moved in the last step.
extern "C" uint32_t ep_get_active(State* out) {
    PxU32 count = 0;
    PxActor** active = scene->getActiveActors(count);
    for (PxU32 i = 0; i < count; ++i) read(static_cast<PxRigidDynamic*>(active[i]), out[i]);
    return count;
}

// The other direction: the game moves kinematic bodies.
extern "C" void ep_set_targets(const State* in, uint32_t count) {
    for (uint32_t i = 0; i < count; ++i) {
        const State& s = in[i];
        bodies[s.id]->setKinematicTarget(PxTransform(PxVec3(s.position[0], s.position[1], s.position[2]),
                                                     PxQuat(s.rotation[0], s.rotation[1], s.rotation[2], s.rotation[3])));
    }
}
