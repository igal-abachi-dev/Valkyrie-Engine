// The car on PhysX's Vehicle SDK, assembled by PhysX's own four-wheel-drive example
// classes (compiled from the PhysX checkout, not copied here).
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <mutex>
#include <vector>

#include "PxPhysicsAPI.h"
#include "snippetvehiclecommon/SnippetVehicleHelpers.h"
#include "snippetvehiclecommon/enginedrivetrain/EngineDrivetrain.h"
#include "snippetvehiclecommon/serialization/BaseSerialization.h"
#include "snippetvehiclecommon/serialization/EngineDrivetrainSerialization.h"

#include "cars.h"

using namespace physx;
using namespace snippetvehicle;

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
        PxInitVehicleExtension(*g_foundation);
    });
}

struct PhysxCars final : Cars {
    PxDefaultCpuDispatcher* dispatcher;
    PxScene* scene;
    PxMaterial* material;
    PxVehiclePhysXMaterialFriction friction[1];
    PxVehiclePhysXSimulationContext context;
    std::vector<std::unique_ptr<EngineDriveVehicle>> cars;

    PhysxCars(int count, float slope, int threads, bool forces_at_road) {
        const float a = slope * 3.14159265f / 180.0f;
        const PxVec3 gravity(0, -9.81f * std::cos(a), -9.81f * std::sin(a));
        dispatcher = PxDefaultCpuDispatcherCreate(threads > 1 ? PxU32(threads) : 0, nullptr,
                                                  PxDefaultCpuDispatcherWaitForWorkMode::eWAIT_FOR_WORK, 8192);
        PxSceneDesc sd(g_physics->getTolerancesScale());
        sd.gravity = gravity;
        sd.cpuDispatcher = dispatcher;
        sd.filterShader = VehicleFilterShader;
        sd.solverType = PxSolverType::eTGS;
        sd.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM;
        scene = g_physics->createScene(sd);
        material = g_physics->createMaterial(1.0f, 1.0f, 0.0f);

        // The ground the wheels' rays see. The chassis never reaches it in these tests.
        PxRigidStatic* ground = PxCreatePlane(*g_physics, PxPlane(0, 1, 0, 0), *material);
        PxShape* shape = nullptr;
        ground->getShapes(&shape, 1);
        shape->setFlag(PxShapeFlag::eSIMULATION_SHAPE, false);
        shape->setFlag(PxShapeFlag::eSCENE_QUERY_SHAPE, true);
        scene->addActor(*ground);

        friction[0].material = material;
        friction[0].friction = 1.0f;

        const char* data = std::getenv("VEHICLE_DATA");
        for (int i = 0; i < count; ++i) {
            auto car = std::make_unique<EngineDriveVehicle>();
            if (!data || !readBaseParamsFromJsonFile(data, "Base.json", car->mBaseParams) ||
                !readEngineDrivetrainParamsFromJsonFile(data, "EngineDrive.json", car->mEngineDriveParams)) {
                std::fprintf(stderr, "cannot read vehicle data; set VEHICLE_DATA\n");
                std::exit(1);
            }
            if (forces_at_road) {
                // Offsets are from the suspension frame, 0.108 m under the centre of mass, which rides 0.508 m up.
                for (auto& wheel : car->mBaseParams.suspensionComplianceParams) {
                    wheel.tireForceAppPoint.clear();
                    wheel.tireForceAppPoint.addPair(0.0f, PxVec3(0.0f, -0.40f, 0.0f));
                    wheel.suspForceAppPoint.clear();
                    wheel.suspForceAppPoint.addPair(0.0f, PxVec3(0.0f, -0.40f, 0.0f));
                }
            }
            setPhysXIntegrationParams(car->mBaseParams.axleDescription, friction, 1, 1.0f, car->mPhysXParams);
            if (!car->initialize(*g_physics, PxCookingParams(PxTolerancesScale()), *material,
                                 EngineDriveVehicle::eDIFFTYPE_FOURWHEELDRIVE)) {
                std::fprintf(stderr, "vehicle setup failed\n");
                std::exit(1);
            }
            car->setUpActor(*scene, PxTransform(PxVec3((i % 20) * 8.0f, 0.0f, (i / 20) * 12.0f)), "car");
            const PxU32 first = car->mEngineDriveParams.gearBoxParams.neutralGear + 1;
            car->mEngineDriveState.gearboxState.currentGear = first;
            car->mEngineDriveState.gearboxState.targetGear = first;
            car->mTransmissionCommandState.targetGear = PxVehicleEngineDriveTransmissionCommandState::eAUTOMATIC_GEAR;
            cars.push_back(std::move(car));
        }

        context.setToDefault();
        context.frame.lngAxis = PxVehicleAxes::ePosZ;
        context.frame.latAxis = PxVehicleAxes::ePosX;
        context.frame.vrtAxis = PxVehicleAxes::ePosY;
        context.scale.scale = 1.0f;
        context.gravity = gravity;
        context.physxScene = scene;
        context.physxActorUpdateMode = PxVehiclePhysXActorUpdateMode::eAPPLY_ACCELERATION;
    }

    ~PhysxCars() override {
        for (auto& car : cars) car->destroy();
        scene->release();
        material->release();
        dispatcher->release();
    }

    void input(int i, float throttle, float steer, float brake) override {
        EngineDriveVehicle& car = *cars[i];
        car.mCommandState.brakes[0] = brake;
        car.mCommandState.nbBrakes = 1;
        car.mCommandState.throttle = throttle;
        car.mCommandState.steer = steer;
    }

    void step() override {
        for (auto& car : cars) {
            const PxRigidBody* body = car->mPhysXState.physxActor.rigidBody;
            const float speed = body->getLinearVelocity().dot(body->getGlobalPose().q.getBasisVector2());
            // As PhysX's example does: more substeps at low speed.
            car->mComponentSequence.setSubsteps(car->mComponentSequenceSubstepGroupHandle, speed < 5.0f ? 3 : 1);
            car->step(1.0f / 60.0f, context);
        }
        scene->simulate(1.0f / 60.0f);
        scene->fetchResults(true);
    }

    CarState state(int i) const override {
        const PxRigidBody* body = cars[i]->mPhysXState.physxActor.rigidBody;
        const PxTransform pose = body->getGlobalPose();
        const PxVec3 p = pose.transform(body->getCMassLocalPose()).p, v = body->getLinearVelocity();
        return {{p.x, p.y, p.z},
                v.dot(pose.q.getBasisVector2()),
                {v.x, v.y, v.z},
                body->getAngularVelocity().y,
                pose.q.getBasisVector1().y};
    }
};
}  // namespace

Cars* make_physx(int count, float slope, int threads) {
    init();
    return new PhysxCars(count, slope, threads, false);
}

Cars* make_physx_road(int count, float slope, int threads) {
    init();
    return new PhysxCars(count, slope, threads, true);
}
