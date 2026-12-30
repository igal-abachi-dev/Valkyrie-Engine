// The reference: Jolt's own vehicle code, built from the same description as our module.
#include <Jolt/Jolt.h>
#include <Jolt/Core/Factory.h>
#include <Jolt/Core/JobSystemThreadPool.h>
#include <Jolt/Core/TempAllocator.h>
#include <Jolt/Physics/Body/BodyCreationSettings.h>
#include <Jolt/Physics/Collision/Shape/BoxShape.h>
#include <Jolt/Physics/Collision/Shape/OffsetCenterOfMassShape.h>
#include <Jolt/Physics/Collision/Shape/RotatedTranslatedShape.h>
#include <Jolt/Physics/PhysicsSystem.h>
#include <Jolt/Physics/Vehicle/MotorcycleController.h>
#include <Jolt/Physics/Vehicle/TrackedVehicleController.h>
#include <Jolt/Physics/Vehicle/VehicleCollisionTester.h>
#include <Jolt/Physics/Vehicle/VehicleConstraint.h>
#include <Jolt/RegisterTypes.h>

#include <mutex>
#include <vector>

#include "desc.h"

using namespace JPH;

namespace {
constexpr ObjectLayer STATIC = 0, MOVING = 1;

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

void init() {
    static std::once_flag once;
    std::call_once(once, [] {
        RegisterDefaultAllocator();
        Factory::sInstance = new Factory();
        RegisterTypes();
    });
}

struct World {
    BroadPhase broad;
    ObjectVsBroad object_vs_broad;
    Pairs pairs;
    TempAllocatorImpl temp{128 * 1024 * 1024};
    JobSystemThreadPool jobs;
    PhysicsSystem system;
    std::vector<BodyID> bodies;
    struct Car { Ref<VehicleConstraint> constraint; BodyID body; int kind; };
    std::vector<Car> cars;
    explicit World(int threads) : jobs(cMaxPhysicsJobs, cMaxPhysicsBarriers, threads - 1) {}
};

Vec3 vec(const float* f) { return Vec3(f[0], f[1], f[2]); }
void curve(LinearCurve& to, const Curve& from) {
    to.Clear();
    for (int i = 0; i < from.n; ++i) to.AddPoint(from.points[i][0], from.points[i][1]);
}
void wheel(WheelSettings& to, const WheelDesc& d) {
    to.mPosition = vec(d.position);
    to.mSuspensionDirection = vec(d.suspension_direction).Normalized();
    to.mSteeringAxis = vec(d.steering_axis).Normalized();
    to.mWheelUp = vec(d.wheel_up).Normalized();
    to.mWheelForward = vec(d.wheel_forward).Normalized();
    to.mEnableSuspensionForcePoint = d.use_force_point != 0;
    to.mSuspensionForcePoint = vec(d.force_point);
    to.mRadius = d.radius;
    to.mWidth = d.width;
    to.mSuspensionMinLength = d.suspension_min;
    to.mSuspensionMaxLength = d.suspension_max;
    to.mSuspensionPreloadLength = d.preload;
    to.mSuspensionSpring = SpringSettings(d.spring_mode == 0 ? ESpringMode::FrequencyAndDamping : ESpringMode::StiffnessAndDamping,
                                          d.spring, d.damper);
}
void drivetrain(VehicleEngineSettings& e, VehicleTransmissionSettings& t, const VehicleDesc& d) {
    e.mMaxTorque = d.engine.max_torque;
    e.mMinRPM = d.engine.min_rpm;
    e.mMaxRPM = d.engine.max_rpm;
    e.mInertia = d.engine.inertia;
    e.mAngularDamping = d.engine.angular_damping;
    curve(e.mNormalizedTorque, d.engine.torque);
    const TransmissionDesc& g = d.transmission;
    t.mMode = g.automatic ? ETransmissionMode::Auto : ETransmissionMode::Manual;
    t.mGearRatios.clear();
    for (int i = 0; i < g.n_forward; ++i) t.mGearRatios.push_back(g.forward[i]);
    t.mReverseGearRatios.clear();
    for (int i = 0; i < g.n_reverse; ++i) t.mReverseGearRatios.push_back(g.reverse[i]);
    t.mSwitchTime = g.switch_time;
    t.mClutchReleaseTime = g.clutch_release_time;
    t.mSwitchLatency = g.switch_latency;
    t.mShiftUpRPM = g.shift_up_rpm;
    t.mShiftDownRPM = g.shift_down_rpm;
    t.mClutchStrength = g.clutch_strength;
}
}  // namespace

extern "C" void* jr_create(const float* gravity, int threads) {
    init();
    World* w = new World(threads);
    w->system.Init(4096, 0, 16384, 8192, w->broad, w->object_vs_broad, w->pairs);
    w->system.SetGravity(vec(gravity));
    return w;
}

extern "C" void jr_destroy(void* world) {
    World* w = static_cast<World*>(world);
    for (auto& c : w->cars) {
        w->system.RemoveStepListener(c.constraint);
        w->system.RemoveConstraint(c.constraint);
    }
    delete w;
}

extern "C" uint32_t jr_add_box(void* world, const float* half, const float* position, const float* rotation,
                               const float* centre, float mass, const float* inertia, float friction) {
    World* w = static_cast<World*>(world);
    RefConst<Shape> shape = new BoxShape(vec(half), 0.02f);
    if (vec(centre) != Vec3::sZero()) {
        RefConst<Shape> moved = RotatedTranslatedShapeSettings(vec(centre), Quat::sIdentity(), shape).Create().Get();
        shape = OffsetCenterOfMassShapeSettings(-vec(centre), moved).Create().Get();
    }
    BodyCreationSettings s(shape, RVec3(vec(position)), Quat(rotation[0], rotation[1], rotation[2], rotation[3]),
                           mass > 0 ? EMotionType::Dynamic : EMotionType::Static, mass > 0 ? MOVING : STATIC);
    s.mFriction = friction;
    if (mass > 0) {
        if (inertia[0] > 0) {
            s.mOverrideMassProperties = EOverrideMassProperties::MassAndInertiaProvided;
            s.mMassPropertiesOverride.mInertia = Mat44::sScale(vec(inertia));
        } else {
            s.mOverrideMassProperties = EOverrideMassProperties::CalculateInertia;
        }
        s.mMassPropertiesOverride.mMass = mass;
        s.mLinearDamping = 0.0f;
        s.mAngularDamping = 0.0f;
    }
    const BodyID id = w->system.GetBodyInterface().CreateAndAddBody(s, mass > 0 ? EActivation::Activate : EActivation::DontActivate);
    w->bodies.push_back(id);
    return uint32_t(w->bodies.size() - 1);
}

extern "C" void jr_body(void* world, uint32_t id, float* out_position, float* out_velocity) {
    World* w = static_cast<World*>(world);
    BodyLockRead lock(w->system.GetBodyLockInterface(), w->bodies[id]);
    const Body& b = lock.GetBody();
    const RVec3 p = b.GetCenterOfMassPosition();
    out_position[0] = float(p.GetX()), out_position[1] = float(p.GetY()), out_position[2] = float(p.GetZ());
    const Vec3 v = b.IsStatic() ? Vec3::sZero() : b.GetLinearVelocity();
    out_velocity[0] = v.GetX(), out_velocity[1] = v.GetY(), out_velocity[2] = v.GetZ();
}

extern "C" void jr_add_vehicle(void* world, uint32_t body_id, const VehicleDesc* desc) {
    World* w = static_cast<World*>(world);
    const VehicleDesc& d = *desc;
    VehicleConstraintSettings v;
    v.mMaxPitchRollAngle = d.max_pitch_roll;
    for (int i = 0; i < d.n_wheels; ++i) {
        const WheelDesc& s = d.wheels[i];
        if (d.kind == TRACKED) {
            WheelSettingsTV* t = new WheelSettingsTV;
            wheel(*t, s);
            t->mLongitudinalFriction = s.track_longitudinal;
            t->mLateralFriction = s.track_lateral;
            v.mWheels.push_back(t);
        } else {
            WheelSettingsWV* c = new WheelSettingsWV;
            wheel(*c, s);
            c->mInertia = s.inertia;
            c->mAngularDamping = s.angular_damping;
            c->mMaxSteerAngle = s.max_steer;
            c->mMaxBrakeTorque = s.brake_torque;
            c->mMaxHandBrakeTorque = s.handbrake_torque;
            curve(c->mLongitudinalFriction, s.longitudinal);
            curve(c->mLateralFriction, s.lateral);
            v.mWheels.push_back(c);
        }
    }
    for (int i = 0; i < d.n_anti_roll; ++i) {
        VehicleAntiRollBar bar;
        bar.mLeftWheel = d.anti_roll[i].left;
        bar.mRightWheel = d.anti_roll[i].right;
        bar.mStiffness = d.anti_roll[i].stiffness;
        v.mAntiRollBars.push_back(bar);
    }
    if (d.kind == TRACKED) {
        TrackedVehicleControllerSettings* c = new TrackedVehicleControllerSettings;
        drivetrain(c->mEngine, c->mTransmission, d);
        for (int t = 0; t < 2; ++t) {
            VehicleTrackSettings& track = c->mTracks[t];
            track.mInertia = d.tracks[t].inertia;
            track.mAngularDamping = d.tracks[t].angular_damping;
            track.mMaxBrakeTorque = d.tracks[t].brake_torque;
            track.mDifferentialRatio = d.tracks[t].ratio;
            track.mDrivenWheel = uint(d.tracks[t].driven_wheel);
            track.mWheels.clear();
            for (int i = 0; i < d.tracks[t].n_wheels; ++i) track.mWheels.push_back(uint(d.tracks[t].wheels[i]));
        }
        v.mController = c;
    } else {
        WheeledVehicleControllerSettings* c;
        if (d.kind == MOTORCYCLE) {
            MotorcycleControllerSettings* m = new MotorcycleControllerSettings;
            m->mMaxLeanAngle = d.lean.max_lean;
            m->mLeanSpringConstant = d.lean.spring;
            m->mLeanSpringDamping = d.lean.damping;
            m->mLeanSpringIntegrationCoefficient = d.lean.integration;
            m->mLeanSpringIntegrationCoefficientDecay = d.lean.integration_decay;
            m->mLeanSmoothingFactor = d.lean.smoothing;
            c = m;
        } else {
            c = new WheeledVehicleControllerSettings;
        }
        drivetrain(c->mEngine, c->mTransmission, d);
        c->mDifferentials.clear();
        for (int i = 0; i < d.n_differentials; ++i) {
            const DifferentialDesc& s = d.differentials[i];
            VehicleDifferentialSettings diff;
            diff.mLeftWheel = s.left;
            diff.mRightWheel = s.right;
            diff.mDifferentialRatio = s.ratio;
            diff.mLeftRightSplit = s.split;
            diff.mLimitedSlipRatio = s.limited_slip;
            diff.mEngineTorqueRatio = s.torque_ratio;
            c->mDifferentials.push_back(diff);
        }
        c->mDifferentialLimitedSlipRatio = d.centre_limited_slip;
        v.mController = c;
    }
    BodyLockWrite lock(w->system.GetBodyLockInterface(), w->bodies[body_id]);
    Body& body = lock.GetBody();
    Ref<VehicleConstraint> constraint = new VehicleConstraint(body, v);
    Ref<VehicleCollisionTester> tester;
    if (d.cast == CAST_SPHERE) tester = new VehicleCollisionTesterCastSphere(MOVING, d.cast_radius);
    else if (d.cast == CAST_CYLINDER) tester = new VehicleCollisionTesterCastCylinder(MOVING);
    else tester = new VehicleCollisionTesterRay(MOVING);
    constraint->SetVehicleCollisionTester(tester);
    w->system.AddConstraint(constraint);
    w->system.AddStepListener(constraint);
    w->cars.push_back({constraint, w->bodies[body_id], d.kind});
}

extern "C" void jr_input(void* world, int car, const Input* in) {
    World* w = static_cast<World*>(world);
    World::Car& c = w->cars[car];
    VehicleController* controller = c.constraint->GetController();
    if (c.kind == TRACKED)
        static_cast<TrackedVehicleController*>(controller)->SetDriverInput(in->forward, in->left_ratio, in->right_ratio, in->brake);
    else
        static_cast<WheeledVehicleController*>(controller)->SetDriverInput(in->forward, in->right, in->brake, in->handbrake);
    if (in->forward != 0 || in->right != 0 || in->brake != 0 || in->handbrake != 0)
        w->system.GetBodyInterface().ActivateBody(c.body);
}

extern "C" void jr_state(void* world, int car, VehicleState* out) {
    World* w = static_cast<World*>(world);
    const World::Car& c = w->cars[car];
    BodyLockRead lock(w->system.GetBodyLockInterface(), c.body);
    const Body& b = lock.GetBody();
    const RVec3 p = b.GetCenterOfMassPosition();
    const Quat q = b.GetRotation();
    const Vec3 v = b.GetLinearVelocity(), o = b.GetAngularVelocity();
    *out = {{float(p.GetX()), float(p.GetY()), float(p.GetZ())},
            {q.GetX(), q.GetY(), q.GetZ(), q.GetW()},
            {v.GetX(), v.GetY(), v.GetZ()},
            {o.GetX(), o.GetY(), o.GetZ()},
            0, 0, 0};
    const VehicleController* controller = c.constraint->GetController();
    if (c.kind == TRACKED) {
        const auto* t = static_cast<const TrackedVehicleController*>(controller);
        out->rpm = t->GetEngine().GetCurrentRPM();
        out->gear = t->GetTransmission().GetCurrentGear();
    } else {
        const auto* t = static_cast<const WheeledVehicleController*>(controller);
        out->rpm = t->GetEngine().GetCurrentRPM();
        out->gear = t->GetTransmission().GetCurrentGear();
    }
    for (const Wheel* wh : c.constraint->GetWheels()) out->wheels_on_ground += wh->HasContact();
}

extern "C" void jr_set_gravity(void* world, int car, const float* gravity) {
    static_cast<World*>(world)->cars[car].constraint->OverrideGravity(vec(gravity));
}

extern "C" void jr_check_every(void* world, int car, int steps) {
    VehicleConstraint* c = static_cast<World*>(world)->cars[car].constraint;
    c->SetNumStepsBetweenCollisionTestActive(uint(steps));
    c->SetNumStepsBetweenCollisionTestInactive(uint(steps));
}

extern "C" void jr_scale_grip(void* world, int car, float scale) {
    VehicleConstraint* c = static_cast<World*>(world)->cars[car].constraint;
    static_cast<WheeledVehicleController*>(c->GetController())->SetTireMaxImpulseCallback(
        [scale](uint, float& out_long, float& out_lat, float suspension, float friction_long, float friction_lat, float, float, float) {
            out_long = scale * friction_long * suspension;
            out_lat = scale * friction_lat * suspension;
        });
}

extern "C" void jr_tyre_friction_only(void* world, int car) {
    static_cast<World*>(world)->cars[car].constraint->SetCombineFriction(
        [](uint, float&, float&, const Body&, const SubShapeID&) {});
}

extern "C" void jr_step(void* world, float dt) {
    World* w = static_cast<World*>(world);
    w->system.Update(dt, 1, &w->temp, &w->jobs);
}
