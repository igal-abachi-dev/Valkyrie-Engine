// The car on Jolt's VehicleConstraint.
#include <Jolt/Jolt.h>
#include <Jolt/Core/Factory.h>
#include <Jolt/Core/JobSystemThreadPool.h>
#include <Jolt/Core/TempAllocator.h>
#include <Jolt/Physics/Body/BodyCreationSettings.h>
#include <Jolt/Physics/Collision/Shape/BoxShape.h>
#include <Jolt/Physics/Collision/Shape/OffsetCenterOfMassShape.h>
#include <Jolt/Physics/Collision/Shape/RotatedTranslatedShape.h>
#include <Jolt/Physics/PhysicsSystem.h>
#include <Jolt/Physics/Vehicle/VehicleCollisionTester.h>
#include <Jolt/Physics/Vehicle/VehicleConstraint.h>
#include <Jolt/Physics/Vehicle/WheeledVehicleController.h>
#include <Jolt/RegisterTypes.h>

#include <cmath>
#include <mutex>
#include <vector>

#include "cars.h"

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

struct JoltCars final : Cars {
    BroadPhase broad;
    ObjectVsBroad object_vs_broad;
    Pairs pairs;
    TempAllocatorImpl temp{128 * 1024 * 1024};
    JobSystemThreadPool jobs;
    PhysicsSystem system;
    std::vector<Body*> bodies;
    std::vector<Ref<VehicleConstraint>> vehicles;

    JoltCars(int count, float slope, int threads) : jobs(cMaxPhysicsJobs, cMaxPhysicsBarriers, threads - 1) {
        system.Init(4096, 0, 16384, 8192, broad, object_vs_broad, pairs);
        const float a = slope * 3.14159265f / 180.0f;
        system.SetGravity(Vec3(0, -9.81f * std::cos(a), -9.81f * std::sin(a)));
        BodyInterface& bi = system.GetBodyInterface();

        BodyCreationSettings ground(new BoxShape(Vec3(3000, 1, 3000)), RVec3(0, -1, 0), Quat::sIdentity(), EMotionType::Static, STATIC);
        ground.mFriction = 1.0f;
        bi.CreateAndAddBody(ground, EActivation::DontActivate);

        // Chassis box of the PhysX example, placed around the same centre of mass.
        const Vec3 centre(0.0f, 0.28f, -0.224f), half(0.84f, 0.65f, 2.47f);
        RefConst<Shape> box = RotatedTranslatedShapeSettings(centre, Quat::sIdentity(), new BoxShape(half)).Create().Get();
        RefConst<Shape> chassis = OffsetCenterOfMassShapeSettings(-centre, box).Create().Get();

        for (int i = 0; i < count; ++i) {
            BodyCreationSettings s(chassis, RVec3((i % 20) * 8.0f, 0.67f, (i / 20) * 12.0f), Quat::sIdentity(), EMotionType::Dynamic, MOVING);
            s.mOverrideMassProperties = EOverrideMassProperties::MassAndInertiaProvided;
            s.mMassPropertiesOverride.mMass = 2014.4f;
            s.mMassPropertiesOverride.mInertia = Mat44::sScale(Vec3(3200.0f, 3414.0f, 750.0f));
            s.mLinearDamping = 0.0f;
            s.mAngularDamping = 0.0f;
            s.mAllowSleeping = false;
            Body* body = bi.CreateBody(s);
            bi.AddBody(body->GetID(), EActivation::Activate);

            VehicleConstraintSettings v;
            const float z[2] = {1.269f, -1.594f};
            for (int w = 0; w < 4; ++w) {
                WheelSettingsWV* wheel = new WheelSettingsWV;
                const bool front = w < 2;
                wheel->mPosition = Vec3(w % 2 ? -0.795f : 0.795f, -0.108f, z[front ? 0 : 1]);
                wheel->mRadius = 0.3433f;
                wheel->mWidth = 0.315f;
                wheel->mSuspensionMinLength = 0.0f;
                wheel->mSuspensionMaxLength = 0.2211f;
                wheel->mSuspensionSpring = SpringSettings(ESpringMode::StiffnessAndDamping, 32833.3f, 8528.1f);
                wheel->mInertia = 1.1717f;
                wheel->mMaxSteerAngle = front ? 0.5236f : 0.0f;
                wheel->mMaxBrakeTorque = 1875.0f;
                wheel->mMaxHandBrakeTorque = 0.0f;
                // Tyres saturate at about the slip where PhysX's stiffness reaches a friction of 1.
                wheel->mLongitudinalFriction.Clear();
                wheel->mLongitudinalFriction.AddPoint(0.0f, 0.0f);
                wheel->mLongitudinalFriction.AddPoint(0.23f, 1.0f);
                wheel->mLongitudinalFriction.AddPoint(1.0f, 1.0f);
                wheel->mLateralFriction.Clear();
                wheel->mLateralFriction.AddPoint(0.0f, 0.0f);
                wheel->mLateralFriction.AddPoint(2.7f, 1.0f);
                wheel->mLateralFriction.AddPoint(90.0f, 1.0f);
                v.mWheels.push_back(wheel);
            }
            WheeledVehicleControllerSettings* c = new WheeledVehicleControllerSettings;
            c->mEngine.mMaxTorque = 500.0f;
            c->mEngine.mMinRPM = 100.0f;
            c->mEngine.mMaxRPM = 5730.0f;
            c->mEngine.mInertia = 1.0f;
            c->mEngine.mAngularDamping = 0.15f;
            c->mEngine.mNormalizedTorque.Clear();
            c->mEngine.mNormalizedTorque.AddPoint(0.0f, 1.0f);
            c->mEngine.mNormalizedTorque.AddPoint(1.0f, 1.0f);
            c->mTransmission.mMode = ETransmissionMode::Auto;
            c->mTransmission.mGearRatios = {4.0f, 2.0f, 1.5f, 1.1f, 1.0f};
            c->mTransmission.mReverseGearRatios = {-4.0f};
            c->mTransmission.mSwitchTime = 0.5f;
            c->mTransmission.mShiftUpRPM = 3724.0f;
            c->mTransmission.mShiftDownRPM = 2865.0f;
            c->mTransmission.mClutchStrength = 10.0f;
            c->mDifferentials.resize(2);
            for (int d = 0; d < 2; ++d) {
                c->mDifferentials[d].mLeftWheel = d * 2;
                c->mDifferentials[d].mRightWheel = d * 2 + 1;
                c->mDifferentials[d].mDifferentialRatio = 4.0f;
                c->mDifferentials[d].mEngineTorqueRatio = 0.5f;
            }
            v.mController = c;

            Ref<VehicleConstraint> vehicle = new VehicleConstraint(*body, v);
            vehicle->SetVehicleCollisionTester(new VehicleCollisionTesterRay(MOVING));
            system.AddConstraint(vehicle);
            system.AddStepListener(vehicle);
            bodies.push_back(body);
            vehicles.push_back(vehicle);
        }
    }

    ~JoltCars() override {
        for (auto& v : vehicles) {
            system.RemoveStepListener(v);
            system.RemoveConstraint(v);
        }
    }

    void input(int i, float throttle, float steer, float brake) override {
        static_cast<WheeledVehicleController*>(vehicles[i]->GetController())->SetDriverInput(throttle, steer, brake, 0.0f);
        system.GetBodyInterface().ActivateBody(bodies[i]->GetID());
    }

    void step() override { system.Update(1.0f / 60.0f, 1, &temp, &jobs); }

    CarState state(int i) const override {
        const Body& b = *bodies[i];
        const RVec3 p = b.GetCenterOfMassPosition();
        const Vec3 v = b.GetLinearVelocity();
        const Quat q = b.GetRotation();
        return {{float(p.GetX()), float(p.GetY()), float(p.GetZ())},
                v.Dot(q * Vec3::sAxisZ()),
                {v.GetX(), v.GetY(), v.GetZ()},
                b.GetAngularVelocity().GetY(),
                (q * Vec3::sAxisY()).GetY()};
    }
};
}  // namespace

Cars* make_jolt(int count, float slope, int threads) {
    init();
    return new JoltCars(count, slope, threads);
}
