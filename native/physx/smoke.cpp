// Smoke test for our PhysX build (backlog M0-03.5): drop 100 boxes and move a character for
// 600 steps, twice, on 1 and on 8 threads, and compare every position bit for bit.
// Built and run by `cargo xtask setup`.

#include "PxPhysicsAPI.h"

#include <cstdio>
#include <cstring>
#include <vector>

using namespace physx;

namespace {

struct Errors : PxErrorCallback {
    int count = 0;
    void reportError(PxErrorCode::Enum code, const char* message, const char* file, int line) override {
        if (code == PxErrorCode::eDEBUG_INFO) return;
        ++count;
        std::fprintf(stderr, "PhysX error %d at %s:%d: %s\n", int(code), file, line, message);
    }
};

PxDefaultAllocator allocator;
Errors errors;

// Every position and rotation after every step, as raw bits.
std::vector<PxU32> run(PxPhysics& physics, PxU32 threads) {
    PxDefaultCpuDispatcher* dispatcher = PxDefaultCpuDispatcherCreate(threads);
    PxSceneDesc desc(physics.getTolerancesScale());
    desc.gravity = PxVec3(0.0f, -9.81f, 0.0f);
    desc.cpuDispatcher = dispatcher;
    desc.filterShader = PxDefaultSimulationFilterShader;
    desc.solverType = PxSolverType::eTGS;
    desc.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM;
    PxScene* scene = physics.createScene(desc);
    PxMaterial* material = physics.createMaterial(0.5f, 0.5f, 0.1f);

    PxRigidStatic* ground = PxCreatePlane(physics, PxPlane(0.0f, 1.0f, 0.0f, 0.0f), *material);
    scene->addActor(*ground);

    // A leaning pile, so that the boxes hit each other on the way down.
    std::vector<PxRigidDynamic*> boxes;
    for (int i = 0; i < 100; ++i) {
        const PxVec3 position(float(i % 5) * 0.9f - 2.0f + float(i / 25) * 0.13f, 1.0f + float(i / 25) * 1.1f,
                              float((i / 5) % 5) * 0.9f - 2.0f);
        const PxQuat rotation(float(i % 7) * 0.11f, PxVec3(0.0f, 1.0f, 0.0f));
        PxRigidDynamic* box = PxCreateDynamic(physics, PxTransform(position, rotation),
                                              PxBoxGeometry(0.5f, 0.5f, 0.5f), *material, 1.0f);
        box->setSolverIterationCounts(8, 1);
        scene->addActor(*box);
        boxes.push_back(box);
    }

    PxControllerManager* manager = PxCreateControllerManager(*scene);
    PxCapsuleControllerDesc character;
    character.radius = 0.3f;
    character.height = 1.0f;
    character.position = PxExtendedVec3(-6.0, 1.0, 0.0);
    character.material = material;
    PxController* controller = manager->createController(character);

    std::vector<PxU32> trace;
    auto record = [&trace](const void* data, size_t bytes) {
        const size_t at = trace.size();
        trace.resize(at + bytes / sizeof(PxU32));
        std::memcpy(trace.data() + at, data, bytes);
    };
    for (int step = 0; step < 600; ++step) {
        controller->move(PxVec3(0.03f, -0.1f, 0.0f), 0.001f, 1.0f / 60.0f, PxControllerFilters());
        scene->simulate(1.0f / 60.0f);
        scene->fetchResults(true);
        for (PxRigidDynamic* box : boxes) {
            const PxTransform pose = box->getGlobalPose();
            record(&pose.p, sizeof(pose.p));
            record(&pose.q, sizeof(pose.q));
        }
        const PxExtendedVec3 at = controller->getPosition();
        record(&at.x, sizeof(at.x));
        record(&at.y, sizeof(at.y));
        record(&at.z, sizeof(at.z));
    }

    controller->release();
    manager->release();
    scene->release();
    material->release();
    dispatcher->release();
    return trace;
}

}  // namespace

int main() {
    PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, allocator, errors);
    if (!foundation) return 2;
    PxPhysics* physics = PxCreatePhysics(PX_PHYSICS_VERSION, *foundation, PxTolerancesScale());
    if (!physics) return 2;

    int failures = 0;
    const std::vector<PxU32> first = run(*physics, 1);
    const PxU32 threads[] = {1, 8, 8};
    for (PxU32 n : threads) {
        const std::vector<PxU32> again = run(*physics, n);
        if (again != first) {
            std::fprintf(stderr, "a run on %u threads differs from the first run\n", n);
            ++failures;
        }
    }

    physics->release();
    foundation->release();
    if (errors.count != 0) {
        std::fprintf(stderr, "PhysX reported %d errors\n", errors.count);
        ++failures;
    }
    if (failures == 0) {
        std::printf("100 boxes and a character, 600 steps: 4 runs on 1 and 8 threads match bit for bit\n");
    }
    return failures == 0 ? 0 : 1;
}
