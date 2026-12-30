#include <Jolt/Jolt.h>

#include <Jolt/Core/Factory.h>
#include <Jolt/Core/JobSystemThreadPool.h>
#include <Jolt/Core/TempAllocator.h>
#include <Jolt/Physics/Body/BodyCreationSettings.h>
#include <Jolt/Physics/Collision/Shape/BoxShape.h>
#include <Jolt/Physics/Collision/Shape/CapsuleShape.h>
#include <Jolt/Physics/Collision/Shape/SphereShape.h>
#include <Jolt/Physics/Constraints/FixedConstraint.h>
#include <Jolt/Physics/Constraints/PointConstraint.h>
#include <Jolt/Physics/SoftBody/SoftBodyCreationSettings.h>
#include <Jolt/Physics/SoftBody/SoftBodyMotionProperties.h>
#include <Jolt/Physics/SoftBody/SoftBodySharedSettings.h>
#include <Jolt/Physics/PhysicsSystem.h>
#include <Jolt/Physics/StateRecorderImpl.h>
#include <Jolt/RegisterTypes.h>

#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

#include "shim.h"

using namespace JPH;

namespace {
constexpr ObjectLayer STATIC = 0, MOVING = 1;
constexpr float FAST = 10.0f; // m/s

struct BroadPhase final : BroadPhaseLayerInterface {
    uint GetNumBroadPhaseLayers() const override { return 2; }
    BroadPhaseLayer GetBroadPhaseLayer(ObjectLayer l) const override { return BroadPhaseLayer(uint8(l)); }
};
struct ObjectVsBroad final : ObjectVsBroadPhaseLayerFilter {
    bool ShouldCollide(ObjectLayer a, BroadPhaseLayer b) const override { return a == MOVING || b == BroadPhaseLayer(MOVING); }
};
struct Pairs final : ObjectLayerPairFilter {
    bool ShouldCollide(ObjectLayer a, ObjectLayer b) const override { return a == MOVING || b == MOVING; }
};

struct World {
    BroadPhase broad;
    ObjectVsBroad object_vs_broad;
    Pairs pairs;
    TempAllocatorImpl temp{128 * 1024 * 1024};
    JobSystemThreadPool jobs;
    PhysicsSystem system;
    std::vector<BodyID> bodies;
    int errors = 0;
    int steps = 1;  // collision steps per update
    bool cast_fast = false;
    std::vector<Ref<FixedConstraint>> welds;
    BodyID cloth;
    explicit World(int threads) : jobs(cMaxPhysicsJobs, cMaxPhysicsBarriers, threads - 1) {}
};

void init() {
    static std::once_flag once;
    std::call_once(once, [] {
        RegisterDefaultAllocator();
        Factory::sInstance = new Factory();
        RegisterTypes();
    });
}
}  // namespace

extern "C" void* jolt_create(const BodyDesc* descs, int count, const Params* params, int threads) {
    init();
    World* w = new World(threads);
    // JOLT_TUNED=1: four collision steps and continuous collision, to match the others' defaults.
    // Each setting can also be given alone, to see which one buys what:
    // JOLT_STEPS=n, JOLT_CAST=1, JOLT_CLOTH_ITERATIONS=n.
    const bool tuned = std::getenv("JOLT_TUNED") != nullptr;
    const char* cast_knob = std::getenv("JOLT_CAST");
    // JOLT_CAST=fast: continuous collision only for bodies that move fast.
    w->cast_fast = cast_knob && std::strcmp(cast_knob, "fast") == 0;
    const bool cast = tuned || (cast_knob && !w->cast_fast);
    const char* steps = std::getenv("JOLT_STEPS");
    w->steps = steps ? std::atoi(steps) : tuned ? 4 : 1;
    w->system.Init(16384, 0, 131072, 65536, w->broad, w->object_vs_broad, w->pairs);
    PhysicsSettings settings = w->system.GetPhysicsSettings();
    settings.mAllowSleeping = std::getenv("PHYSICS_SLEEP") != nullptr;
    // Solver settings for the speed-versus-accuracy test; Jolt's defaults when unset.
    if (const char* v = std::getenv("JOLT_VEL")) settings.mNumVelocitySteps = uint(std::atoi(v));
    if (const char* v = std::getenv("JOLT_POS")) settings.mNumPositionSteps = uint(std::atoi(v));
    if (const char* v = std::getenv("JOLT_BAUMGARTE")) settings.mBaumgarte = float(std::atof(v));
    if (const char* v = std::getenv("JOLT_SLOP")) settings.mPenetrationSlop = float(std::atof(v));
    w->system.SetPhysicsSettings(settings);
    w->system.SetGravity(Vec3(params->gravity[0], params->gravity[1], params->gravity[2]));
    BodyInterface& bi = w->system.GetBodyInterface();
    for (int i = 0; i < count; ++i) {
        const BodyDesc& d = descs[i];
        RefConst<Shape> shape;
        if (d.shape == 0)
            shape = new BoxShape(Vec3(d.half[0], d.half[1], d.half[2]), min(0.05f, 0.1f * d.half[1]));
        else if (d.shape == 1)
            shape = new SphereShape(d.half[0]);
        else
            shape = new CapsuleShape(d.half[1], d.half[0]);
        EMotionType motion = d.motion == 0 ? EMotionType::Static : d.motion == 1 ? EMotionType::Kinematic : EMotionType::Dynamic;
        BodyCreationSettings s(shape, RVec3(d.pos[0], d.pos[1], d.pos[2]), Quat::sIdentity(), motion, d.motion == 0 ? STATIC : MOVING);
        s.mFriction = params->friction;
        s.mRestitution = params->restitution;
        s.mApplyGyroscopicForce = params->gyro != 0;
        if (cast) s.mMotionQuality = EMotionQuality::LinearCast;
        s.mLinearDamping = 0.0f;
        s.mAngularDamping = 0.0f;
        s.mLinearVelocity = Vec3(d.vel[0], d.vel[1], d.vel[2]);
        s.mAngularVelocity = Vec3(d.angvel[0], d.angvel[1], d.angvel[2]);
        w->bodies.push_back(bi.CreateAndAddBody(s, EActivation::Activate));
        if (d.pinned) {
            PointConstraintSettings pc;
            pc.mSpace = EConstraintSpace::WorldSpace;
            pc.mPoint1 = pc.mPoint2 = RVec3(d.pin[0], d.pin[1], d.pin[2]);
            w->system.AddConstraint(bi.CreateConstraint(&pc, BodyID(), w->bodies.back()));
        }
    }
    return w;
}

extern "C" void jolt_step(void* p, float dt) {
    World* w = static_cast<World*>(p);
    if (w->cast_fast) {
        // Continuous collision follows each body's speed. It depends only on the current
        // velocities, so a restored snapshot makes the same choices.
        BodyInterface& bi = w->system.GetBodyInterfaceNoLock(); // only this thread touches bodies here
        for (BodyID id : w->bodies)
            if (bi.GetMotionType(id) == EMotionType::Dynamic)
                bi.SetMotionQuality(id, bi.GetLinearVelocity(id).LengthSq() > FAST * FAST ? EMotionQuality::LinearCast : EMotionQuality::Discrete);
    }
    w->errors |= int(w->system.Update(dt, w->steps, &w->temp, &w->jobs));
}

extern "C" int jolt_errors(void* p) { return static_cast<World*>(p)->errors; }

extern "C" void jolt_state(void* p, float* out) {
    World* w = static_cast<World*>(p);
    const BodyInterface& bi = w->system.GetBodyInterface();
    for (BodyID id : w->bodies) {
        RVec3 x = bi.GetPosition(id);
        Quat q = bi.GetRotation(id);
        Vec3 v = bi.GetLinearVelocity(id), a = bi.GetAngularVelocity(id);
        float s[13] = {float(x.GetX()), float(x.GetY()), float(x.GetZ()), q.GetX(), q.GetY(), q.GetZ(), q.GetW(),
                       v.GetX(), v.GetY(), v.GetZ(), a.GetX(), a.GetY(), a.GetZ()};
        std::memcpy(out, s, sizeof s);
        out += 13;
    }
}

extern "C" void jolt_set_velocity(void* p, int body, float x, float y, float z) {
    World* w = static_cast<World*>(p);
    w->system.GetBodyInterface().SetLinearVelocity(w->bodies[body], Vec3(x, y, z));
}

extern "C" int jolt_save(void* p, uint8_t* out, int capacity) {
    World* w = static_cast<World*>(p);
    StateRecorderImpl rec;
    w->system.SaveState(rec);
    std::string data = rec.GetData();
    if (out != nullptr && capacity >= int(data.size())) std::memcpy(out, data.data(), data.size());
    return int(data.size());
}

extern "C" int jolt_restore(void* p, const uint8_t* data, int size) {
    World* w = static_cast<World*>(p);
    StateRecorderImpl rec;
    rec.WriteBytes(data, size_t(size));
    rec.Rewind();
    return w->system.RestoreState(rec) ? 1 : 0;
}

extern "C" void jolt_destroy(void* p) { delete static_cast<World*>(p); }

extern "C" void jolt_weld(void* p, int a, int b) {
    World* w = static_cast<World*>(p);
    FixedConstraintSettings s;
    s.mAutoDetectPoint = true;
    auto* c = static_cast<FixedConstraint*>(w->system.GetBodyInterface().CreateConstraint(&s, w->bodies[a], w->bodies[b]));
    w->system.AddConstraint(c);
    w->welds.push_back(c);
}

extern "C" int jolt_break_welds(void* p, float max_force, float dt) {
    World* w = static_cast<World*>(p);
    int broken = 0;
    for (Ref<FixedConstraint>& c : w->welds) {
        // The impulse is the last collision step's, so divide by that step's length.
        if (c == nullptr || c->GetTotalLambdaPosition().Length() / (dt / float(w->steps)) <= max_force) continue;
        w->system.GetBodyInterface().ActivateConstraint(c);  // the freed bodies must wake
        w->system.RemoveConstraint(c);
        c = nullptr;
        ++broken;
    }
    return broken;
}

extern "C" void jolt_link(void* p, int a, int b, float x, float y, float z) {
    World* w = static_cast<World*>(p);
    PointConstraintSettings s;
    s.mSpace = EConstraintSpace::WorldSpace;
    s.mPoint1 = s.mPoint2 = RVec3(x, y, z);
    w->system.AddConstraint(w->system.GetBodyInterface().CreateConstraint(&s, w->bodies[a], w->bodies[b]));
}

extern "C" void jolt_release(void* p, int body) {
    World* w = static_cast<World*>(p);
    w->system.GetBodyInterface().SetMotionType(w->bodies[body], EMotionType::Dynamic, EActivation::Activate);
}

extern "C" int jolt_awake(void* p) {
    World* w = static_cast<World*>(p);
    const BodyInterface& bi = w->system.GetBodyInterface();
    int n = 0;
    for (BodyID id : w->bodies) n += bi.GetMotionType(id) == EMotionType::Dynamic && bi.IsActive(id);
    return n;
}

extern "C" int jolt_add_cloth(void* p, int n, float spacing, float height) {
    World* w = static_cast<World*>(p);
    Ref<SoftBodySharedSettings> s = new SoftBodySharedSettings;
    float half = 0.5f * spacing * float(n - 1);
    for (int i = 0; i < n; ++i)
        for (int j = 0; j < n; ++j) {
            SoftBodySharedSettings::Vertex v;
            v.mPosition = Float3(float(i) * spacing - half, 0.0f, float(j) * spacing - half);
            v.mInvMass = (i == 0 || i == n - 1) && (j == 0 || j == n - 1) ? 0.0f : float(n * n) / 10.0f;  // 10 kg sheet
            s->mVertices.push_back(v);
        }
    for (int i = 0; i + 1 < n; ++i)
        for (int j = 0; j + 1 < n; ++j) {
            uint32 a = uint32(i * n + j), b = a + 1, c = a + uint32(n), d = c + 1;
            s->AddFace(SoftBodySharedSettings::Face(a, b, c));
            s->AddFace(SoftBodySharedSettings::Face(b, d, c));
        }
    SoftBodySharedSettings::VertexAttributes attr(0.0f, 0.0f, 1.0e-4f);
    s->CreateConstraints(&attr, 1, SoftBodySharedSettings::EBendType::Distance);
    s->Optimize();
    SoftBodyCreationSettings cs(s, RVec3(0, height, 0), Quat::sIdentity(), MOVING);
    cs.mVertexRadius = 0.5f * spacing;
    cs.mAllowSleeping = false;
    const char* iterations = std::getenv("JOLT_CLOTH_ITERATIONS");
    if (iterations) cs.mNumIterations = std::atoi(iterations);
    else if (std::getenv("JOLT_TUNED") != nullptr) cs.mNumIterations = 20;
    w->cloth = w->system.GetBodyInterface().CreateAndAddSoftBody(cs, EActivation::Activate);
    return n * n;
}

extern "C" void jolt_cloth_state(void* p, float* out) {
    World* w = static_cast<World*>(p);
    BodyLockRead lock(w->system.GetBodyLockInterface(), w->cloth);
    const Body& body = lock.GetBody();
    const auto* mp = static_cast<const SoftBodyMotionProperties*>(body.GetMotionProperties());
    RMat44 com = body.GetCenterOfMassTransform();
    for (const SoftBodyVertex& v : mp->GetVertices()) {
        RVec3 x = com * v.mPosition;
        *out++ = float(x.GetX());
        *out++ = float(x.GetY());
        *out++ = float(x.GetZ());
    }
}
