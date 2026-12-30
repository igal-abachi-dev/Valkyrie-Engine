// The little of PhysX the vehicle module needs, with the engine's agreed settings:
// TGS, 8 iterations, push-apart speed capped at 5 m/s, idle workers sleeping.
#include <PxPhysicsAPI.h>

#include <cmath>
#include <cstdint>
#include <map>
#include <mutex>
#include <vector>

using namespace physx;

struct PxwBody {  // mirrors src/physx.rs
    float centre[3], rotation[4], velocity[3], angular[3], inverse_mass, inverse_inertia[9];
};
struct PxwHit { uint32_t body; float distance, point[3], normal[3], friction; };

namespace {
PxDefaultAllocator g_allocator;
PxDefaultErrorCallback g_errors;
PxFoundation* g_foundation;
PxPhysics* g_physics;

void init() {
    static std::once_flag once;
    std::call_once(once, [] {
        g_foundation = PxCreateFoundation(PX_PHYSICS_VERSION, g_allocator, g_errors);
        g_physics = PxCreatePhysics(PX_PHYSICS_VERSION, *g_foundation, PxTolerancesScale(), true);
        PxInitExtensions(*g_physics, nullptr);
    });
}

struct World {
    PxDefaultCpuDispatcher* dispatcher;
    PxScene* scene;
    std::vector<PxRigidActor*> actors;  // index = body id
    std::map<float, PxMaterial*> materials;
    bool owns = true;  // false when the scene belongs to a host program
};

// Every shape except the vehicle's own body, as touches so that steep ones can be passed over.
struct Nearest {
    PxRigidActor* actor = nullptr;
    PxShape* shape = nullptr;
    PxVec3 position, normal;
    float distance = 0.0f;
};

struct Ignore : PxQueryFilterCallback {
    const PxRigidActor* self;
    explicit Ignore(const PxRigidActor* a) : self(a) {}
    PxQueryHitType::Enum preFilter(const PxFilterData&, const PxShape*, const PxRigidActor* actor, PxHitFlags&) override {
        return actor == self ? PxQueryHitType::eNONE : PxQueryHitType::eTOUCH;
    }
    PxQueryHitType::Enum postFilter(const PxFilterData&, const PxQueryHit&, const PxShape*, const PxRigidActor*) override {
        return PxQueryHitType::eTOUCH;
    }
};

}  // namespace

extern "C" void* pxw_create(const float* gravity, int threads) {
    init();
    World* w = new World;
    w->dispatcher = PxDefaultCpuDispatcherCreate(threads > 1 ? PxU32(threads) : 0, nullptr,
                                                 PxDefaultCpuDispatcherWaitForWorkMode::eWAIT_FOR_WORK, 8192);
    PxSceneDesc sd(g_physics->getTolerancesScale());
    sd.gravity = PxVec3(gravity[0], gravity[1], gravity[2]);
    sd.cpuDispatcher = w->dispatcher;
    sd.filterShader = PxDefaultSimulationFilterShader;
    sd.solverType = PxSolverType::eTGS;
    sd.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM;
    w->scene = g_physics->createScene(sd);
    return w;
}

// Join a scene the host already runs. Its bodies get ids, so that wheels can stand on them.
extern "C" void* pxw_attach(void* scene) {
    g_physics = &PxGetPhysics();
    World* w = new World;
    w->dispatcher = nullptr;
    w->scene = static_cast<PxScene*>(scene);
    w->owns = false;
    const PxActorTypeFlags types = PxActorTypeFlag::eRIGID_STATIC | PxActorTypeFlag::eRIGID_DYNAMIC;
    std::vector<PxActor*> found(w->scene->getNbActors(types));
    w->scene->getActors(types, found.data(), PxU32(found.size()));
    for (PxActor* a : found) {
        a->userData = reinterpret_cast<void*>(uintptr_t(w->actors.size()));
        w->actors.push_back(static_cast<PxRigidActor*>(a));
    }
    return w;
}

// Continuous collision only while a body is fast, the engine's rule. The scene must allow it.
extern "C" void pxw_ccd(void* world, uint32_t id, bool on) {
    PxRigidDynamic* body = static_cast<World*>(world)->actors[id]->is<PxRigidDynamic>();
    if (body && bool(body->getRigidBodyFlags() & PxRigidBodyFlag::eENABLE_CCD) != on)
        body->setRigidBodyFlag(PxRigidBodyFlag::eENABLE_CCD, on);
}

// Put a vehicle somewhere else, standing still.
extern "C" void pxw_place(void* world, uint32_t id, const float* position, const float* rotation) {
    PxRigidDynamic* body = static_cast<World*>(world)->actors[id]->is<PxRigidDynamic>();
    if (!body) return;
    body->setGlobalPose(PxTransform(PxVec3(position[0], position[1], position[2]),
                                    PxQuat(rotation[0], rotation[1], rotation[2], rotation[3])));
    body->setLinearVelocity(PxVec3(0.0f));
    body->setAngularVelocity(PxVec3(0.0f));
}

extern "C" void pxw_destroy(void* world) {
    World* w = static_cast<World*>(world);
    if (!w->owns) {
        delete w;  // the host releases its own scene
        return;
    }
    w->scene->release();
    for (PxRigidActor* a : w->actors) a->release();
    for (auto& m : w->materials) m.second->release();
    w->dispatcher->release();
    delete w;
}

// mass 0 makes a fixed box. centre = where the box sits relative to the body's centre of mass.
extern "C" uint32_t pxw_add_box(void* world, const float* half, const float* position, const float* rotation,
                                const float* centre, float mass, const float* inertia, float friction) {
    World* w = static_cast<World*>(world);
    PxMaterial*& material = w->materials[friction];
    if (!material) material = g_physics->createMaterial(friction, friction, 0.0f);
    const PxTransform pose(PxVec3(position[0], position[1], position[2]),
                           PxQuat(rotation[0], rotation[1], rotation[2], rotation[3]));
    PxRigidActor* actor = mass > 0 ? static_cast<PxRigidActor*>(g_physics->createRigidDynamic(pose))
                                   : static_cast<PxRigidActor*>(g_physics->createRigidStatic(pose));
    PxShape* shape = PxRigidActorExt::createExclusiveShape(*actor, PxBoxGeometry(half[0], half[1], half[2]), *material);
    shape->setLocalPose(PxTransform(PxVec3(centre[0], centre[1], centre[2])));
    if (mass > 0) {
        PxRigidDynamic* body = static_cast<PxRigidDynamic*>(actor);
        if (inertia[0] > 0) {
            body->setMass(mass);
            body->setMassSpaceInertiaTensor(PxVec3(inertia[0], inertia[1], inertia[2]));
        } else {
            const PxVec3 com(0.0f);
            PxRigidBodyExt::setMassAndUpdateInertia(*body, mass, &com);
        }
        body->setSolverIterationCounts(8, 1);
        body->setMaxDepenetrationVelocity(5.0f);
        body->setLinearDamping(0.0f);
        body->setAngularDamping(0.0f);
        body->setMaxAngularVelocity(50.0f);
    }
    actor->userData = reinterpret_cast<void*>(uintptr_t(w->actors.size()));
    w->scene->addActor(*actor);
    w->actors.push_back(actor);
    return uint32_t(w->actors.size() - 1);
}

extern "C" void pxw_body(void* world, uint32_t id, PxwBody* out) {
    const World* w = static_cast<const World*>(world);
    const PxRigidActor* actor = w->actors[id];
    const PxTransform pose = actor->getGlobalPose();
    *out = {};
    const PxRigidDynamic* body = actor->is<PxRigidDynamic>();
    const PxTransform mass_frame = body ? pose.transform(body->getCMassLocalPose()) : pose;
    const PxVec3 c = mass_frame.p;
    out->centre[0] = c.x, out->centre[1] = c.y, out->centre[2] = c.z;
    out->rotation[0] = pose.q.x, out->rotation[1] = pose.q.y, out->rotation[2] = pose.q.z, out->rotation[3] = pose.q.w;
    if (!body) return;
    const PxVec3 v = body->getLinearVelocity(), o = body->getAngularVelocity(), ii = body->getMassSpaceInvInertiaTensor();
    out->velocity[0] = v.x, out->velocity[1] = v.y, out->velocity[2] = v.z;
    out->angular[0] = o.x, out->angular[1] = o.y, out->angular[2] = o.z;
    out->inverse_mass = body->getInvMass();
    const PxMat33 r(mass_frame.q);
    const PxMat33 world_inertia = r * PxMat33::createDiagonal(ii) * r.getTranspose();
    for (int col = 0; col < 3; ++col)
        for (int row = 0; row < 3; ++row) out->inverse_inertia[col * 3 + row] = world_inertia(row, col);
}

extern "C" void pxw_add_velocity(void* world, uint32_t id, const float* v, const float* angular) {
    PxRigidDynamic* body = static_cast<World*>(world)->actors[id]->is<PxRigidDynamic>();
    if (!body) return;
    body->addForce(PxVec3(v[0], v[1], v[2]), PxForceMode::eVELOCITY_CHANGE);
    body->addTorque(PxVec3(angular[0], angular[1], angular[2]), PxForceMode::eVELOCITY_CHANGE);
}

extern "C" void pxw_shift(void* world, uint32_t id, const float* by) {
    PxRigidActor* actor = static_cast<World*>(world)->actors[id];
    PxTransform pose = actor->getGlobalPose();
    pose.p += PxVec3(by[0], by[1], by[2]);
    actor->setGlobalPose(pose, false);
}

extern "C" bool pxw_sleeping(void* world, uint32_t id) {
    const PxRigidDynamic* body = static_cast<World*>(world)->actors[id]->is<PxRigidDynamic>();
    return body && body->isSleeping();
}

// A loose body that is moving or could be: fixed bodies are never awake.
extern "C" bool pxw_awake(void* world, uint32_t id) {
    const PxRigidDynamic* body = static_cast<World*>(world)->actors[id]->is<PxRigidDynamic>();
    return body && !body->isSleeping();
}

extern "C" void pxw_sleep(void* world, uint32_t id, bool asleep) {
    PxRigidDynamic* body = static_cast<World*>(world)->actors[id]->is<PxRigidDynamic>();
    if (!body) return;
    if (asleep) body->putToSleep();
    else body->wakeUp();
}

// shape 0 ray, 1 sphere, 2 cylinder. Returns the nearest hit whose normal points up enough.
extern "C" bool pxw_cast(const void* world, uint32_t ignore, int shape, float radius, float half_width,
                         const float* origin, const float* rotation, const float* direction, float length,
                         const float* up_axis, float min_up, PxwHit* out) {
    const PxVec3 up(up_axis[0], up_axis[1], up_axis[2]);
    const World* w = static_cast<const World*>(world);
    const PxVec3 from(origin[0], origin[1], origin[2]), dir = PxVec3(direction[0], direction[1], direction[2]).getNormalized();
    Ignore filter(w->actors[ignore]);
    const PxQueryFilterData data(PxQueryFlag::eSTATIC | PxQueryFlag::eDYNAMIC | PxQueryFlag::ePREFILTER);
    const PxHitFlags flags = PxHitFlag::ePOSITION | PxHitFlag::eNORMAL | PxHitFlag::eFACE_INDEX;

    Nearest kept;
    bool found = false;
    const auto consider = [&](const auto& h) {
        const bool overlapping = h.distance <= 0.0f;
        const PxVec3 normal = overlapping ? -dir : h.normal;
        if (normal.dot(up) <= min_up || (found && h.distance >= kept.distance)) return;
        kept = {h.actor, h.shape, overlapping ? from : h.position, normal, overlapping ? 0.0f : h.distance};
        found = true;
    };
    if (shape == 0) {
        PxRaycastBufferN<16> hits;
        w->scene->raycast(from, dir, length, hits, flags, data, &filter);
        for (PxU32 i = 0; i < hits.getNbTouches(); ++i) consider(hits.getTouch(i));
    } else {
        PxSweepBufferN<16> hits;
        const PxTransform pose(from, PxQuat(rotation[0], rotation[1], rotation[2], rotation[3]));
        if (shape == 1) {
            w->scene->sweep(PxSphereGeometry(radius), pose, dir, length, hits, flags, data, &filter);
        } else {
            // PhysX's own cylinder (axis along x), with the edges rounded as Jolt rounds them.
            const float round = 0.1f * PxMin(radius, half_width);
            const PxConvexCoreGeometry geometry(PxConvexCore::Cylinder(2.0f * (half_width - round), radius - round), round);
            w->scene->sweep(geometry, pose, dir, length, hits, flags, data, &filter);
        }
        for (PxU32 i = 0; i < hits.getNbTouches(); ++i) consider(hits.getTouch(i));
    }
    if (!found) return false;

    const uint32_t id = uint32_t(reinterpret_cast<uintptr_t>(kept.actor->userData));
    PxMaterial* material = nullptr;
    kept.shape->getMaterials(&material, 1);
    out->body = id;
    out->distance = kept.distance;
    out->point[0] = kept.position.x, out->point[1] = kept.position.y, out->point[2] = kept.position.z;
    out->normal[0] = kept.normal.x, out->normal[1] = kept.normal.y, out->normal[2] = kept.normal.z;
    out->friction = material ? material->getDynamicFriction() : 1.0f;
    return true;
}

extern "C" void pxw_step(void* world, float dt) {
    World* w = static_cast<World*>(world);
    w->scene->simulate(dt);
    w->scene->fetchResults(true);
}
