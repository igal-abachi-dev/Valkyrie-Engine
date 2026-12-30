// The scene the physics wrapper made most recently, so that vehicles can join it.
#include <PxPhysicsAPI.h>

extern "C" void* valk_newest_scene() {
    physx::PxPhysics& physics = PxGetPhysics();
    physx::PxScene* scene = nullptr;
    if (const physx::PxU32 n = physics.getNbScenes()) physics.getScenes(&scene, 1, n - 1);
    return scene;
}
