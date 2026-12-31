// PhysX 5.9.1 behind shim.h. Settings from spikes.md section 2; see the physx skill.
#include "shim.h"

#include <PxPhysicsAPI.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <map>
#include <mutex>
#include <string>
#include <tuple>
#include <utility>
#include <vector>

using namespace physx;

namespace {

constexpr float CCD_SPEED = 10.0f;      // m/s: faster bodies are swept (spike 2)
constexpr float PUSH_APART = 5.0f;      // m/s
constexpr PxU32 POSITION_ITERATIONS = 8;
constexpr PxU32 VELOCITY_ITERATIONS = 1;
constexpr size_t SCRATCH = 16 * 1024 * 1024;

// PhysX has one error callback for the whole process. What this thread is working on says which
// world a message is about, and which entity. A worker running a task knows only the world.
thread_local const vp_scene* t_scene = nullptr;
thread_local uint64_t t_key = 0;

struct Working {
    Working(const vp_scene* scene, uint64_t key) { t_scene = scene, t_key = key; }
    ~Working() { t_scene = nullptr, t_key = 0; }
};

struct Message {
    const vp_scene* scene;
    uint64_t key;
    std::string text;
};
std::mutex g_messages_lock;
std::vector<Message> g_messages;

struct Errors final : PxErrorCallback {
    void reportError(PxErrorCode::Enum code, const char* message, const char*, int) override {
        if (code == PxErrorCode::eDEBUG_INFO) return;
        // A warning is something PhysX went on from, so it must not stop the simulation.
        if (code == PxErrorCode::eDEBUG_WARNING || code == PxErrorCode::ePERF_WARNING) {
            static std::atomic<int> shown{0};
            if (shown.fetch_add(1) < 16) std::fprintf(stderr, "PhysX warning: %s\n", message);
            return;
        }
        std::lock_guard<std::mutex> lock(g_messages_lock);
        if (g_messages.size() < 16) g_messages.push_back({t_scene, t_key, message});
    }
};

// PhysX 5.9.1 lists every controller manager of the process in one array and locks nothing
// around it, so two worlds making or releasing theirs at once would corrupt it.
std::mutex g_managers_lock;

PxDefaultAllocator g_allocator;
Errors g_errors;
PxPhysics* g_physics = nullptr;
// A prism of radius 1 and half length 1 along x, near enough a cylinder. Wheels sweep it against
// triangles, where PhysX's own cylinder (a convex core) finds contacts only now and then.
PxConvexMesh* g_cylinder = nullptr;
constexpr PxU32 SIDES = 48;

PxConvexMesh* make_cylinder() {
    PxVec3 points[2 * SIDES];
    for (PxU32 i = 0; i < SIDES; ++i) {
        const float angle = PxTwoPi * float(i) / float(SIDES);
        const float y = PxCos(angle), z = PxSin(angle);
        points[2 * i] = PxVec3(-1.0f, y, z);
        points[2 * i + 1] = PxVec3(1.0f, y, z);
    }
    PxConvexMeshDesc desc;
    desc.points.count = 2 * SIDES;
    desc.points.stride = sizeof(PxVec3);
    desc.points.data = points;
    desc.flags = PxConvexFlag::eCOMPUTE_CONVEX;
    desc.vertexLimit = 255;
    const PxCookingParams cooking{g_physics->getTolerancesScale()};
    return PxCreateConvexMesh(cooking, desc, g_physics->getPhysicsInsertionCallback());
}

// PhysX allows one foundation in a process, and it lives as long as the process.
PxPhysics* physics() {
    static std::once_flag once;
    std::call_once(once, [] {
        PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, g_allocator, g_errors);
        if (!foundation) return;
        g_physics = PxCreatePhysics(PX_PHYSICS_VERSION, *foundation, PxTolerancesScale());
        if (g_physics) PxInitExtensions(*g_physics, nullptr);
        if (g_physics) g_cylinder = make_cylinder();
    });
    return g_physics;
}

PxVec3 vec(const float v[3]) { return PxVec3(v[0], v[1], v[2]); }
void put(float out[3], const PxVec3& v) { out[0] = v.x, out[1] = v.y, out[2] = v.z; }
PxTransform transform(const vp_pose& p) {
    return PxTransform(vec(p.position), PxQuat(p.rotation[0], p.rotation[1], p.rotation[2], p.rotation[3]).getNormalized());
}
uint64_t key_of(const PxActor* actor) { return reinterpret_cast<uint64_t>(actor->userData); }

// word0: the bit of the layer the shape is in; word1: the layers it passes through.
PxFilterFlags filter(PxFilterObjectAttributes a, PxFilterData fa, PxFilterObjectAttributes b, PxFilterData fb,
                     PxPairFlags& flags, const void*, PxU32) {
    if ((fa.word1 & fb.word0) || (fb.word1 & fa.word0)) return PxFilterFlag::eSUPPRESS;
    if (PxFilterObjectIsTrigger(a) || PxFilterObjectIsTrigger(b)) {
        flags = PxPairFlag::eTRIGGER_DEFAULT;
        return PxFilterFlag::eDEFAULT;
    }
    flags = PxPairFlag::eCONTACT_DEFAULT | PxPairFlag::eDETECT_CCD_CONTACT | PxPairFlag::eNOTIFY_TOUCH_FOUND |
            PxPairFlag::eNOTIFY_TOUCH_LOST | PxPairFlag::eNOTIFY_CONTACT_POINTS;
    return PxFilterFlag::eDEFAULT;
}

struct Events final : PxSimulationEventCallback {
    std::vector<vp_contact> contacts;
    std::vector<vp_trigger> triggers;
    std::vector<vp_pair> parted;  // contacts that ended
    // How many pairs of shapes hold each trigger and what is in it, so that a body of several
    // shapes enters with its first and leaves with its last.
    std::map<std::pair<uint64_t, uint64_t>, uint32_t> inside;

    // Forgets a body that is taken out. Given back under the same key it enters anew.
    void forget(uint64_t key) {
        for (auto it = inside.begin(); it != inside.end();)
            it = it->first.first == key || it->first.second == key ? inside.erase(it) : std::next(it);
    }

    void onContact(const PxContactPairHeader& header, const PxContactPair* pairs, PxU32 count) override {
        if (header.flags & (PxContactPairHeaderFlag::eREMOVED_ACTOR_0 | PxContactPairHeaderFlag::eREMOVED_ACTOR_1)) return;
        // PhysX speaks of each pair of shapes; the engine of each pair of bodies, once.
        bool first_touch = false;
        PxVec3 at(0.0f), normal(0.0f);
        float impulse = 0.0f;
        PxU32 touching = 0;
        for (PxU32 i = 0; i < count; ++i) {
            if (pairs[i].flags & PxContactPairFlag::eACTOR_PAIR_LOST_TOUCH) {
                const uint64_t first = key_of(header.actors[0]), second = key_of(header.actors[1]);
                parted.push_back({std::min(first, second), std::max(first, second)});
            }
            if (!(pairs[i].events & PxPairFlag::eNOTIFY_TOUCH_FOUND)) continue;
            first_touch = first_touch || (pairs[i].flags & PxContactPairFlag::eACTOR_PAIR_HAS_FIRST_TOUCH);
            PxContactPairPoint points[8];
            const PxU32 n = pairs[i].extractContacts(points, 8);
            for (PxU32 p = 0; p < n; ++p) {
                at += points[p].position;
                normal += points[p].normal;
                impulse += points[p].impulse.magnitude();
            }
            touching += n;
        }
        if (!first_touch || touching == 0) return;
        vp_contact c = {};
        at *= 1.0f / float(touching);
        normal.normalizeSafe();
        c.impulse = impulse;
        c.a = key_of(header.actors[0]);
        c.b = key_of(header.actors[1]);
        // PhysX's normal points from the second shape to the first.
        if (c.b < c.a) {
            std::swap(c.a, c.b);
            normal = -normal;
        }
        put(c.position, at);
        put(c.normal, normal);
        contacts.push_back(c);
    }

    void onTrigger(PxTriggerPair* pairs, PxU32 count) override {
        // Shapes that arrive are counted before those that go, so that a body whose one shape
        // takes over from another in the same step has not left.
        for (const bool arriving : {true, false}) {
            for (PxU32 i = 0; i < count; ++i) {
                // A removed body was forgotten when it was taken out.
                if (pairs[i].flags & (PxTriggerPairFlag::eREMOVED_SHAPE_TRIGGER | PxTriggerPairFlag::eREMOVED_SHAPE_OTHER))
                    continue;
                if ((pairs[i].status == PxPairFlag::eNOTIFY_TOUCH_FOUND) != arriving) continue;
                const uint64_t trigger = key_of(pairs[i].triggerActor), other = key_of(pairs[i].otherActor);
                if (arriving) {
                    if (inside[{trigger, other}]++ == 0) triggers.push_back({trigger, other, 1u});
                    continue;
                }
                const auto held = inside.find({trigger, other});
                if (held != inside.end() && --held->second == 0) {
                    inside.erase(held);
                    triggers.push_back({trigger, other, 0u});
                }
            }
        }
    }

    void onConstraintBreak(PxConstraintInfo*, PxU32) override {}  // read from the joints after the step
    void onWake(PxActor**, PxU32) override {}
    void onSleep(PxActor**, PxU32) override {}
    void onAdvance(const PxRigidBody* const*, const PxTransform*, const PxU32) override {}
};

struct Dispatcher final : PxCpuDispatcher {
    vp_submit submit = nullptr;
    void* context = nullptr;
    PxU32 workers = 1;
    void submitTask(PxBaseTask& task) override { submit(context, &task); }
    PxU32 getWorkerCount() const override { return workers; }
};

struct Body {
    PxRigidActor* actor = nullptr;
    uint32_t motion = VP_STATIC;
    bool was_asleep = false;
    // For a link of a ragdoll: which tree, and which body it hangs from.
    int32_t tree = -1;
    int32_t parent = -1;
    // What the World has written since the last step. A link's pose and speed cannot be set on
    // their own, so they are turned into joint angles for the whole tree at once.
    bool has_pose = false, has_velocity = false;
    PxTransform pose = PxTransform(PxIdentity);
    PxVec3 linear = PxVec3(0.0f), angular = PxVec3(0.0f);
    // Links take no impulses, so these are spread over the next step as forces.
    PxVec3 push = PxVec3(0.0f), twist = PxVec3(0.0f), faster = PxVec3(0.0f), spin = PxVec3(0.0f);
};

struct Tree {
    PxArticulationReducedCoordinate* articulation = nullptr;
    std::vector<int32_t> links;  // parents before children
    bool dirty = false;
};

struct Joint {
    PxJoint* joint = nullptr;
    uint64_t key = 0;
    bool reported = false;
};

struct Character {
    PxController* controller = nullptr;
    uint64_t key = 0;
    uint32_t mask_in = 0, mask_ignores = 0;
};

// Loose things are pushed through their centre, or they tip over.
struct Push final : PxUserControllerHitReport {
    float seconds = 1.0f / 60.0f;
    void onShapeHit(const PxControllerShapeHit& hit) override {
        PxRigidBody* body = hit.actor->is<PxRigidBody>();
        if (!body || (body->getRigidBodyFlags() & PxRigidBodyFlag::eKINEMATIC)) return;
        PxVec3 along = hit.dir - hit.controller->getUpDirection() * hit.dir.dot(hit.controller->getUpDirection());
        if (along.magnitudeSquared() < 1e-6f) return;
        along.normalize();
        // Up to the speed of the character, with the strength of a person (about 500 N).
        const float wanted = hit.length / seconds - body->getLinearVelocity().dot(along);
        if (wanted <= 0.0f) return;
        const float impulse = PxMin(wanted * body->getMass(), 500.0f * seconds);
        if (body->is<PxArticulationLink>())
            body->addForce(along * (impulse / seconds), PxForceMode::eFORCE);  // links take no impulses
        else
            body->addForce(along * impulse, PxForceMode::eIMPULSE);
    }
    void onControllerHit(const PxControllersHit&) override {}
    void onObstacleHit(const PxControllerObstacleHit&) override {}
};

// Without it a moving platform leaves its rider behind.
struct Ride final : PxControllerBehaviorCallback {
    PxControllerBehaviorFlags getBehaviorFlags(const PxShape&, const PxActor&) override {
        return PxControllerBehaviorFlag::eCCT_CAN_RIDE_ON_OBJECT;
    }
    PxControllerBehaviorFlags getBehaviorFlags(const PxController&) override { return PxControllerBehaviorFlags(0); }
    PxControllerBehaviorFlags getBehaviorFlags(const PxObstacle&) override {
        return PxControllerBehaviorFlag::eCCT_CAN_RIDE_ON_OBJECT;
    }
};

}  // namespace

struct vp_scene {
    Dispatcher dispatcher;
    Events events;
    Push push;
    Ride ride;
    PxScene* scene = nullptr;
    PxControllerManager* characters_manager = nullptr;
    std::vector<uint8_t> scratch = std::vector<uint8_t>(SCRATCH + 16);
    std::vector<Body> bodies;
    std::vector<int32_t> free_bodies;
    std::vector<Tree> trees;
    std::vector<int32_t> free_trees;
    std::vector<Joint> joints;
    std::vector<int32_t> free_joints;
    std::vector<Character> characters;
    std::vector<int32_t> free_characters;
    std::map<std::pair<float, float>, PxMaterial*> materials;
    std::vector<vp_state> states;
    std::vector<uint64_t> broken;

    PxMaterial* material(float friction, float restitution) {
        PxMaterial*& found = materials[{friction, restitution}];
        if (!found) found = g_physics->createMaterial(friction, friction, restitution);
        return found;
    }

    int32_t keep(const Body& body) {
        if (free_bodies.empty()) {
            bodies.push_back(body);
            return int32_t(bodies.size() - 1);
        }
        const int32_t handle = free_bodies.back();
        free_bodies.pop_back();
        bodies[size_t(handle)] = body;
        return handle;
    }
};

namespace {

// The rotation from the parent's side of a joint to the child's, as the angles PhysX counts.
PxVec3 rotation_vector(PxQuat q) {
    if (q.w < 0.0f) q = -q;
    const PxVec3 v(q.x, q.y, q.z);
    const float sine = v.magnitude();
    if (sine < 1e-9f) return v * 2.0f;
    return v * (2.0f * std::atan2(sine, q.w) / sine);
}

// Puts a whole ragdoll where its links are said to be, moving as they are said to move.
void place(vp_scene* s, Tree& tree) {
    for (int32_t handle : tree.links) {
        Body& b = s->bodies[size_t(handle)];
        PxArticulationLink* link = static_cast<PxArticulationLink*>(b.actor);
        if (!b.has_pose) b.pose = link->getGlobalPose();
        if (!b.has_velocity) b.linear = link->getLinearVelocity(), b.angular = link->getAngularVelocity();
    }
    for (int32_t handle : tree.links) {
        const Body& b = s->bodies[size_t(handle)];
        PxArticulationLink* link = static_cast<PxArticulationLink*>(b.actor);
        if (b.parent < 0) {
            tree.articulation->setRootGlobalPose(b.pose, false);
            tree.articulation->setRootLinearVelocity(b.linear, false);
            tree.articulation->setRootAngularVelocity(b.angular, false);
            continue;
        }
        const Body& up = s->bodies[size_t(b.parent)];
        PxArticulationJointReducedCoordinate* joint = link->getInboundJoint();
        const PxTransform parent_frame = up.pose.transform(joint->getParentPose());
        const PxTransform child_frame = b.pose.transform(joint->getChildPose());
        const PxVec3 angles = rotation_vector(parent_frame.q.getConjugate() * child_frame.q);
        // How fast the child turns against its parent, along the axes of its side of the joint.
        const PxVec3 rates = child_frame.q.rotateInv(b.angular - up.angular);
        if (joint->getJointType() == PxArticulationJointType::eSPHERICAL) {
            const PxArticulationAxis::Enum axes[3] = {PxArticulationAxis::eTWIST, PxArticulationAxis::eSWING1,
                                                      PxArticulationAxis::eSWING2};
            for (int i = 0; i < 3; ++i) {
                joint->setJointPosition(axes[i], angles[i]);
                joint->setJointVelocity(axes[i], rates[i]);
            }
        } else if (joint->getJointType() != PxArticulationJointType::eFIX) {
            joint->setJointPosition(PxArticulationAxis::eTWIST, angles.x);
            joint->setJointVelocity(PxArticulationAxis::eTWIST, rates.x);
        }
    }
    for (int32_t handle : tree.links) s->bodies[size_t(handle)].has_pose = s->bodies[size_t(handle)].has_velocity = false;
    tree.articulation->updateKinematic(PxArticulationKinematicFlag::ePOSITION | PxArticulationKinematicFlag::eVELOCITY);
    tree.dirty = false;
}

}  // namespace

extern "C" {

vp_scene* vp_create(const float gravity[3], vp_submit submit, void* context, uint32_t workers) {
    if (!physics()) return nullptr;
    vp_scene* s = new vp_scene;
    s->dispatcher.submit = submit;
    s->dispatcher.context = context;
    s->dispatcher.workers = workers ? workers : 1;
    PxSceneDesc desc(g_physics->getTolerancesScale());
    desc.gravity = vec(gravity);
    desc.cpuDispatcher = &s->dispatcher;
    desc.filterShader = filter;
    desc.simulationEventCallback = &s->events;
    desc.solverType = PxSolverType::eTGS;
    desc.flags |= PxSceneFlag::eENABLE_ENHANCED_DETERMINISM | PxSceneFlag::eENABLE_CCD;
    s->scene = g_physics->createScene(desc);
    if (!s->scene) {
        delete s;
        return nullptr;
    }
    return s;
}

void vp_release(vp_scene* s) {
    {
        std::lock_guard<std::mutex> lock(g_messages_lock);
        g_messages.erase(std::remove_if(g_messages.begin(), g_messages.end(), [s](const Message& m) { return m.scene == s; }),
                         g_messages.end());
    }
    if (s->characters_manager) {
        std::lock_guard<std::mutex> lock(g_managers_lock);
        s->characters_manager->release();
    }
    for (Joint& j : s->joints)
        if (j.joint) j.joint->release();
    for (Tree& t : s->trees)
        if (t.articulation) t.articulation->release();
    for (Body& b : s->bodies)
        if (b.actor && b.tree < 0) b.actor->release();
    for (auto& m : s->materials) m.second->release();
    s->scene->release();
    delete s;
}

void vp_say(vp_scene* s, uint32_t severity, const char* text) {
    const Working working(s, 0);
    const PxErrorCode::Enum code = severity == VP_WARNING ? PxErrorCode::eDEBUG_WARNING : PxErrorCode::eINTERNAL_ERROR;
    g_errors.reportError(code, text, "", 0);
}

void vp_run_task(const vp_scene* s, void* task) {
    const Working working(s, 0);
    PxBaseTask* t = static_cast<PxBaseTask*>(task);
    t->run();
    t->release();
}

uint32_t vp_errors(vp_scene* s, char* out, uint32_t capacity, uint64_t* key) {
    std::lock_guard<std::mutex> lock(g_messages_lock);
    uint32_t count = 0;
    if (capacity) out[0] = 0;
    *key = 0;
    size_t kept = 0;
    for (size_t i = 0; i < g_messages.size(); ++i) {
        Message& m = g_messages[i];
        if (m.scene && m.scene != s) {
            if (kept != i) g_messages[kept] = std::move(m);
            ++kept;
        } else if (!count++) {
            if (capacity) std::snprintf(out, capacity, "%s", m.text.c_str());
            *key = m.key;
        }
    }
    g_messages.erase(g_messages.begin() + kept, g_messages.end());
    return count;
}

namespace {

// Gives an actor its shape.
bool dress(vp_scene* s, PxRigidActor* actor, const vp_body* d, const vp_shape* shape, const PxTransform& on_body) {
    PxMaterial* material = s->material(d->friction, d->restitution);
    const PxCookingParams cooking{g_physics->getTolerancesScale()};
    PxShape* made = nullptr;
    PxTransform local(vec(shape->offset));
    switch (shape->kind) {
    case VP_BOX:
        made = PxRigidActorExt::createExclusiveShape(*actor, PxBoxGeometry(vec(shape->half)), *material);
        break;
    case VP_SPHERE:
        made = PxRigidActorExt::createExclusiveShape(*actor, PxSphereGeometry(shape->radius), *material);
        break;
    case VP_CAPSULE:
        made = PxRigidActorExt::createExclusiveShape(*actor, PxCapsuleGeometry(shape->radius, shape->half_height), *material);
        local.q = PxQuat(PxHalfPi, PxVec3(0.0f, 0.0f, 1.0f));  // PhysX capsules lie along x
        break;
    case VP_HULL: {
        PxConvexMeshDesc desc;
        desc.points.count = shape->point_count;
        desc.points.stride = 12;
        desc.points.data = shape->points;
        desc.flags = PxConvexFlag::eCOMPUTE_CONVEX;
        desc.vertexLimit = 255;
        PxConvexMesh* mesh = PxCreateConvexMesh(cooking, desc, g_physics->getPhysicsInsertionCallback());
        if (mesh) {
            made = PxRigidActorExt::createExclusiveShape(*actor, PxConvexMeshGeometry(mesh), *material);
            mesh->release();  // the shape keeps its own reference
        }
        break;
    }
    case VP_MESH: {
        PxTriangleMeshDesc desc;
        desc.points.count = shape->point_count;
        desc.points.stride = 12;
        desc.points.data = shape->points;
        desc.triangles.count = shape->index_count / 3;
        desc.triangles.stride = 12;
        desc.triangles.data = shape->indices;
        PxTriangleMesh* mesh = PxCreateTriangleMesh(cooking, desc, g_physics->getPhysicsInsertionCallback());
        if (mesh) {
            made = PxRigidActorExt::createExclusiveShape(*actor, PxTriangleMeshGeometry(mesh), *material);
            mesh->release();
        }
        break;
    }
    case VP_HEIGHT_FIELD: {
        const PxU32 along_x = shape->columns, along_z = shape->rows;
        float tallest = 0.001f;
        for (PxU32 i = 0; i < along_x * along_z; ++i) tallest = PxMax(tallest, std::fabs(shape->heights[i]));
        const float unit = tallest / 32000.0f;
        std::vector<PxHeightFieldSample> samples(size_t(along_x) * along_z);
        std::memset(samples.data(), 0, samples.size() * sizeof(PxHeightFieldSample));
        // PhysX counts its rows along x and its columns along z.
        for (PxU32 x = 0; x < along_x; ++x)
            for (PxU32 z = 0; z < along_z; ++z)
                samples[size_t(x) * along_z + z].height = PxI16(std::lround(shape->heights[size_t(z) * along_x + x] / unit));
        PxHeightFieldDesc desc;
        desc.nbRows = along_x;
        desc.nbColumns = along_z;
        desc.format = PxHeightFieldFormat::eS16_TM;
        desc.samples.data = samples.data();
        desc.samples.stride = sizeof(PxHeightFieldSample);
        PxHeightField* field = PxCreateHeightField(desc, g_physics->getPhysicsInsertionCallback());
        if (field) {
            made = PxRigidActorExt::createExclusiveShape(
                *actor, PxHeightFieldGeometry(field, PxMeshGeometryFlags(), unit, shape->spacing, shape->spacing), *material);
            field->release();
        }
        break;
    }
    default: break;
    }
    if (!made) return false;
    made->setLocalPose(on_body * local);
    const PxFilterData data(1u << (d->layer & 31u), d->ignores, 0, 0);
    made->setSimulationFilterData(data);
    made->setQueryFilterData(data);
    if (d->flags & VP_TRIGGER) {
        made->setFlag(PxShapeFlag::eSIMULATION_SHAPE, false);
        made->setFlag(PxShapeFlag::eTRIGGER_SHAPE, true);
    }
    return true;
}

// Gives an actor all its shapes, each part with its own surface and layers.
bool dress_all(vp_scene* s, PxRigidActor* actor, const vp_body* d, const vp_shape* shape, const vp_part* parts,
               uint32_t part_count) {
    if (!dress(s, actor, d, shape, PxTransform(PxIdentity))) return false;
    for (uint32_t i = 0; i < part_count; ++i) {
        vp_body own = *d;
        own.friction = parts[i].friction;
        own.restitution = parts[i].restitution;
        own.layer = parts[i].layer;
        own.ignores = parts[i].ignores;
        if (!dress(s, actor, &own, &parts[i].shape, transform(parts[i].pose))) return false;
    }
    return true;
}

// Gives a body or a link its mass and settings.
void weigh(PxRigidBody* body, const vp_body* d) {
    if (d->mass > 0.0f)
        PxRigidBodyExt::setMassAndUpdateInertia(*body, d->mass, nullptr, true);
    else
        PxRigidBodyExt::updateMassAndInertia(*body, d->density, nullptr, true);
    if (d->inertia[0] > 0.0f && d->inertia[1] > 0.0f && d->inertia[2] > 0.0f) {
        body->setCMassLocalPose(PxTransform(vec(d->centre)));
        body->setMassSpaceInertiaTensor(vec(d->inertia));
    }
    body->setMaxDepenetrationVelocity(PUSH_APART);
    body->setLinearDamping(d->linear_damping);
    body->setAngularDamping(d->angular_damping);
    if (d->flags & VP_WEIGHTLESS) body->setActorFlag(PxActorFlag::eDISABLE_GRAVITY, true);
}

}  // namespace

int32_t vp_add_body(vp_scene* s, const vp_body* d, const vp_shape* shape, const vp_part* parts,
                    uint32_t part_count) {
    const Working working(s, d->key);
    const PxTransform pose = transform(d->pose);
    PxRigidActor* actor = nullptr;
    PxRigidDynamic* body = nullptr;
    if (d->motion == VP_STATIC) {
        actor = g_physics->createRigidStatic(pose);
    } else {
        body = g_physics->createRigidDynamic(pose);
        actor = body;
        if (body && d->motion == VP_KINEMATIC) body->setRigidBodyFlag(PxRigidBodyFlag::eKINEMATIC, true);
    }
    if (!actor) return -1;
    actor->userData = reinterpret_cast<void*>(d->key);
    if (!dress_all(s, actor, d, shape, parts, part_count)) {
        actor->release();
        return -1;
    }
    if (body) {
        weigh(body, d);
        body->setSolverIterationCounts(POSITION_ITERATIONS, VELOCITY_ITERATIONS);
        if (d->flags & VP_ALWAYS_AWAKE) body->setSleepThreshold(0.0f);
        if (d->locks) body->setRigidDynamicLockFlags(PxRigidDynamicLockFlags(PxU8(d->locks)));
    }
    s->scene->addActor(*actor);
    if (body && d->motion == VP_DYNAMIC) {
        body->setLinearVelocity(vec(d->linear));
        body->setAngularVelocity(vec(d->angular));
    }
    return s->keep(Body{actor, d->motion, false});
}

int32_t vp_begin_ragdoll(vp_scene* s) {
    Tree tree;
    tree.articulation = g_physics->createArticulationReducedCoordinate();
    if (!tree.articulation) return -1;
    tree.articulation->setArticulationFlag(PxArticulationFlag::eDRIVE_LIMITS_ARE_FORCES, true);
    tree.articulation->setSolverIterationCounts(POSITION_ITERATIONS, VELOCITY_ITERATIONS);
    if (s->free_trees.empty()) {
        s->trees.push_back(std::move(tree));
        return int32_t(s->trees.size() - 1);
    }
    const int32_t at = s->free_trees.back();
    s->free_trees.pop_back();
    s->trees[size_t(at)] = std::move(tree);
    return at;
}

int32_t vp_add_link(vp_scene* s, int32_t ragdoll, const vp_body* d, const vp_shape* shape, const vp_part* parts,
                    uint32_t part_count, int32_t parent, const vp_joint* j) {
    const Working working(s, d->key);
    Tree& tree = s->trees[size_t(ragdoll)];
    PxArticulationLink* above =
        parent < 0 ? nullptr : static_cast<PxArticulationLink*>(s->bodies[size_t(parent)].actor);
    PxArticulationLink* link = tree.articulation->createLink(above, transform(d->pose));
    if (!link) return -1;
    link->userData = reinterpret_cast<void*>(d->key);
    if (!dress_all(s, link, d, shape, parts, part_count)) {
        link->release();
        return -1;
    }
    weigh(link, d);
    if (d->flags & VP_ALWAYS_AWAKE) tree.articulation->setSleepThreshold(0.0f);
    if (above && j) {
        PxArticulationJointReducedCoordinate* joint = link->getInboundJoint();
        joint->setParentPose(transform(j->frame_second));
        joint->setChildPose(transform(j->frame_first));
        const bool limited = j->lower < j->upper;
        if (j->kind == VP_HINGE) {
            joint->setJointType(limited ? PxArticulationJointType::eREVOLUTE
                                        : PxArticulationJointType::eREVOLUTE_UNWRAPPED);
            joint->setMotion(PxArticulationAxis::eTWIST,
                             limited ? PxArticulationMotion::eLIMITED : PxArticulationMotion::eFREE);
            if (limited) joint->setLimitParams(PxArticulationAxis::eTWIST, PxArticulationLimit(j->lower, j->upper));
            if (j->motor_force > 0.0f) {
                PxArticulationDrive drive(0.0f, 1.0e6f, j->motor_force, PxArticulationDriveType::eFORCE);
                joint->setDriveParams(PxArticulationAxis::eTWIST, drive);
                joint->setDriveVelocity(PxArticulationAxis::eTWIST, j->motor_speed);
            }
        } else if (j->kind == VP_BALL) {
            joint->setJointType(PxArticulationJointType::eSPHERICAL);
            joint->setMotion(PxArticulationAxis::eTWIST, PxArticulationMotion::eFREE);
            const float cone = PxClamp(j->upper, 0.01f, PxPi - 0.01f);
            for (PxArticulationAxis::Enum axis : {PxArticulationAxis::eSWING1, PxArticulationAxis::eSWING2}) {
                joint->setMotion(axis, j->upper > 0.0f ? PxArticulationMotion::eLIMITED : PxArticulationMotion::eFREE);
                if (j->upper > 0.0f) joint->setLimitParams(axis, PxArticulationLimit(-cone, cone));
            }
        } else {
            joint->setJointType(PxArticulationJointType::eFIX);
        }
    }
    Body body{link, VP_DYNAMIC, false, ragdoll, parent};
    body.has_pose = body.has_velocity = true;
    body.pose = transform(d->pose);
    body.linear = vec(d->linear);
    body.angular = vec(d->angular);
    const int32_t handle = s->keep(body);
    tree.links.push_back(handle);
    return handle;
}

void vp_end_ragdoll(vp_scene* s, int32_t ragdoll) {
    Tree& tree = s->trees[size_t(ragdoll)];
    if (tree.links.empty()) {
        // Nothing could be made of it, and PhysX crashes on adding a ragdoll without links.
        tree.articulation->release();
        tree = Tree{};
        s->free_trees.push_back(ragdoll);
        return;
    }
    s->scene->addArticulation(*tree.articulation);
    place(s, tree);
}

void vp_remove_body(vp_scene* s, int32_t handle) {
    const Working working(s, 0);
    Body& b = s->bodies[size_t(handle)];
    if (b.tree >= 0 && b.actor) {
        // The first link to go takes the tree with it.
        const int32_t ragdoll = b.tree;
        Tree& tree = s->trees[size_t(ragdoll)];
        for (int32_t link : tree.links) {
            PxRigidActor*& actor = s->bodies[size_t(link)].actor;
            if (actor) s->events.forget(key_of(actor));
            actor = nullptr;
        }
        tree.articulation->release();
        tree = Tree{};
        s->free_trees.push_back(ragdoll);
    } else if (b.actor) {
        s->events.forget(key_of(b.actor));
        b.actor->release();
    }
    b = Body{};
    s->free_bodies.push_back(handle);
}

void vp_set_pose(vp_scene* s, int32_t handle, const vp_pose* pose) {
    const Working working(s, key_of(s->bodies[handle].actor));
    Body& b = s->bodies[size_t(handle)];
    if (b.tree < 0) {
        b.actor->setGlobalPose(transform(*pose));
        return;
    }
    b.pose = transform(*pose);
    b.has_pose = true;
    s->trees[size_t(b.tree)].dirty = true;
}

void vp_set_velocity(vp_scene* s, int32_t handle, const float linear[3], const float angular[3]) {
    const Working working(s, key_of(s->bodies[handle].actor));
    Body& b = s->bodies[size_t(handle)];
    if (b.motion != VP_DYNAMIC) return;
    if (b.tree >= 0) {
        b.linear = vec(linear);
        b.angular = vec(angular);
        b.has_velocity = true;
        s->trees[size_t(b.tree)].dirty = true;
        return;
    }
    PxRigidDynamic* body = static_cast<PxRigidDynamic*>(b.actor);
    body->setLinearVelocity(vec(linear));
    body->setAngularVelocity(vec(angular));
}

void vp_set_sleep(vp_scene* s, int32_t handle, uint32_t asleep, float time_left, uint32_t report) {
    const Working working(s, key_of(s->bodies[handle].actor));
    Body& b = s->bodies[size_t(handle)];
    if (b.motion != VP_DYNAMIC) return;
    if (b.tree >= 0) {
        PxArticulationReducedCoordinate* tree = s->trees[size_t(b.tree)].articulation;
        if (asleep)
            tree->putToSleep();
        else
            tree->setWakeCounter(time_left);
    } else if (asleep) {
        static_cast<PxRigidDynamic*>(b.actor)->putToSleep();
    } else {
        static_cast<PxRigidDynamic*>(b.actor)->setWakeCounter(time_left);
    }
    // A sleeping body is left out of what a step reports. When the caller's own record does not
    // yet say that it sleeps, it is reported once, so that it comes to say so.
    b.was_asleep = asleep != 0 && report == 0;
}

void vp_set_target(vp_scene* s, int32_t handle, const vp_pose* pose) {
    const Working working(s, key_of(s->bodies[handle].actor));
    static_cast<PxRigidDynamic*>(s->bodies[size_t(handle)].actor)->setKinematicTarget(transform(*pose));
}

namespace {

bool sleeping(const vp_scene* s, const Body& b) {
    return b.tree >= 0 ? s->trees[size_t(b.tree)].articulation->isSleeping()
                       : static_cast<const PxRigidDynamic*>(b.actor)->isSleeping();
}

}  // namespace

void vp_accelerate(vp_scene* s, int32_t handle, const float acceleration[3]) {
    const Body& b = s->bodies[size_t(handle)];
    PxRigidBody* body = static_cast<PxRigidBody*>(b.actor);
    if (!sleeping(s, b)) body->addForce(vec(acceleration), PxForceMode::eACCELERATION, false);
}

void vp_set_weightless(vp_scene* s, int32_t handle, uint32_t weightless) {
    s->bodies[size_t(handle)].actor->setActorFlag(PxActorFlag::eDISABLE_GRAVITY, weightless != 0);
}

void vp_set_gravity(vp_scene* s, const float gravity[3]) { s->scene->setGravity(vec(gravity)); }

void vp_impulse(vp_scene* s, int32_t handle, const float linear[3], const float angular[3]) {
    const Working working(s, key_of(s->bodies[handle].actor));
    Body& b = s->bodies[size_t(handle)];
    if (b.motion != VP_DYNAMIC) return;
    if (b.tree >= 0) {
        b.push += vec(linear);
        b.twist += vec(angular);
        return;
    }
    PxRigidBody* body = static_cast<PxRigidBody*>(b.actor);
    body->addForce(vec(linear), PxForceMode::eIMPULSE);
    body->addTorque(vec(angular), PxForceMode::eIMPULSE);
}

int32_t vp_add_joint(vp_scene* s, const vp_joint* d) {
    const Working working(s, d->key);
    PxRigidActor* first = s->bodies[size_t(d->first)].actor;
    PxRigidActor* second = d->second < 0 ? nullptr : s->bodies[size_t(d->second)].actor;
    const PxTransform a = transform(d->frame_first), b = transform(d->frame_second);
    PxJoint* joint = nullptr;
    switch (d->kind) {
    case VP_FIXED:
        joint = PxFixedJointCreate(*g_physics, first, a, second, b);
        break;
    case VP_HINGE: {
        // PhysX measures limits and motors of its second actor against its first, and the World
        // means the first body against the second, or against the world.
        PxRevoluteJoint* hinge = PxRevoluteJointCreate(*g_physics, second, b, first, a);
        if (!hinge) break;
        if (d->lower < d->upper) {
            hinge->setLimit(PxJointAngularLimitPair(d->lower, d->upper));
            hinge->setRevoluteJointFlag(PxRevoluteJointFlag::eLIMIT_ENABLED, true);
        }
        if (d->motor_force > 0.0f) {
            hinge->setDriveVelocity(d->motor_speed);
            hinge->setDriveForceLimit(d->motor_force);
            hinge->setRevoluteJointFlag(PxRevoluteJointFlag::eDRIVE_ENABLED, true);
        }
        joint = hinge;
        break;
    }
    case VP_SLIDER: {
        PxD6Joint* slider = PxD6JointCreate(*g_physics, second, b, first, a);
        if (!slider) break;
        if (d->lower < d->upper) {
            slider->setMotion(PxD6Axis::eX, PxD6Motion::eLIMITED);
            slider->setLinearLimit(PxD6Axis::eX, PxJointLinearLimitPair(g_physics->getTolerancesScale(), d->lower, d->upper));
        } else {
            slider->setMotion(PxD6Axis::eX, PxD6Motion::eFREE);
        }
        if (d->motor_force > 0.0f) {
            slider->setDrive(PxD6Drive::eX, PxD6JointDrive(0.0f, 1.0e6f, d->motor_force));
            slider->setDriveVelocity(PxVec3(d->motor_speed, 0.0f, 0.0f), PxVec3(0.0f));
        }
        joint = slider;
        break;
    }
    case VP_BALL: {
        PxSphericalJoint* ball = PxSphericalJointCreate(*g_physics, first, a, second, b);
        if (!ball) break;
        if (d->upper > 0.0f) {
            const float cone = PxClamp(d->upper, 0.01f, PxPi - 0.01f);
            ball->setLimitCone(PxJointLimitCone(cone, cone));
            ball->setSphericalJointFlag(PxSphericalJointFlag::eLIMIT_ENABLED, true);
        }
        joint = ball;
        break;
    }
    case VP_DISTANCE: {
        PxDistanceJoint* rope = PxDistanceJointCreate(*g_physics, first, a, second, b);
        if (!rope) break;
        rope->setMaxDistance(PxMax(d->upper, d->lower));
        rope->setMinDistance(d->lower);
        rope->setDistanceJointFlag(PxDistanceJointFlag::eMAX_DISTANCE_ENABLED, true);
        rope->setDistanceJointFlag(PxDistanceJointFlag::eMIN_DISTANCE_ENABLED, d->lower > 0.0f);
        if (d->stiffness > 0.0f) {
            rope->setStiffness(d->stiffness);
            rope->setDamping(d->damping);
            rope->setTolerance(0.0f);  // else the spring starts a little past its length
            rope->setDistanceJointFlag(PxDistanceJointFlag::eSPRING_ENABLED, true);
        }
        joint = rope;
        break;
    }
    default: break;
    }
    if (!joint) return -1;
    if (d->break_force > 0.0f || d->break_torque > 0.0f)
        joint->setBreakForce(d->break_force > 0.0f ? d->break_force : PX_MAX_F32,
                             d->break_torque > 0.0f ? d->break_torque : PX_MAX_F32);
    // PhysX lets joined bodies pass through each other unless told otherwise.
    joint->setConstraintFlag(PxConstraintFlag::eCOLLISION_ENABLED, d->contact != 0);
    joint->setConstraintFlag(PxConstraintFlag::eDRIVE_LIMITS_ARE_FORCES, true);

    int32_t handle;
    if (s->free_joints.empty()) {
        handle = int32_t(s->joints.size());
        s->joints.emplace_back();
    } else {
        handle = s->free_joints.back();
        s->free_joints.pop_back();
    }
    s->joints[size_t(handle)] = Joint{joint, d->key, false};
    return handle;
}

void vp_remove_joint(vp_scene* s, int32_t handle) {
    const Working working(s, 0);
    Joint& j = s->joints[size_t(handle)];
    j.joint->release();
    j.joint = nullptr;
    s->free_joints.push_back(handle);
}

void vp_simulate(vp_scene* s, float seconds) {
    const Working working(s, 0);
    s->events.contacts.clear();
    s->events.triggers.clear();
    s->events.parted.clear();
    for (Tree& tree : s->trees)
        if (tree.articulation && tree.dirty) place(s, tree);
    for (Body& b : s->bodies) {
        if (!b.actor || b.motion != VP_DYNAMIC) continue;
        PxRigidBody* body = static_cast<PxRigidBody*>(b.actor);
        const bool fast = body->getLinearVelocity().magnitudeSquared() > CCD_SPEED * CCD_SPEED;
        // Links are not swept; for them PhysX widens contacts by their speed instead.
        const PxRigidBodyFlag::Enum mode =
            b.tree >= 0 ? PxRigidBodyFlag::eENABLE_SPECULATIVE_CCD : PxRigidBodyFlag::eENABLE_CCD;
        const bool swept = body->getRigidBodyFlags() & mode;
        if (fast != swept) body->setRigidBodyFlag(mode, fast);
        if (b.tree < 0) continue;
        const float per_second = 1.0f / seconds;
        if (!b.push.isZero()) body->addForce(b.push * per_second, PxForceMode::eFORCE);
        if (!b.twist.isZero()) body->addTorque(b.twist * per_second, PxForceMode::eFORCE);
        if (!b.faster.isZero()) body->addForce(b.faster * per_second, PxForceMode::eACCELERATION);
        if (!b.spin.isZero()) body->addTorque(b.spin * per_second, PxForceMode::eACCELERATION);
        b.push = b.twist = b.faster = b.spin = PxVec3(0.0f);
    }
    void* scratch = reinterpret_cast<void*>((reinterpret_cast<uintptr_t>(s->scratch.data()) + 15) & ~uintptr_t(15));
    s->scene->simulate(seconds, nullptr, scratch, PxU32(SCRATCH));
}

uint32_t vp_ready(vp_scene* s) { return s->scene->checkResults(false) ? 1 : 0; }

void vp_fetch(vp_scene* s) {
    const Working working(s, 0);
    s->scene->fetchResults(true);
    s->states.clear();
    for (size_t i = 0; i < s->bodies.size(); ++i) {
        Body& b = s->bodies[i];
        if (!b.actor || b.motion != VP_DYNAMIC) continue;
        PxRigidBody* body = static_cast<PxRigidBody*>(b.actor);
        const bool asleep = sleeping(s, b);
        if (asleep && b.was_asleep) continue;
        b.was_asleep = asleep;
        vp_state state = {};
        state.key = key_of(body);
        state.handle = int32_t(i);
        state.asleep = asleep ? 1 : 0;
        const PxTransform pose = body->getGlobalPose();
        put(state.pose.position, pose.p);
        state.pose.rotation[0] = pose.q.x, state.pose.rotation[1] = pose.q.y;
        state.pose.rotation[2] = pose.q.z, state.pose.rotation[3] = pose.q.w;
        put(state.linear, body->getLinearVelocity());
        put(state.angular, body->getAngularVelocity());
        if (!asleep)
            state.time_left = b.tree >= 0 ? s->trees[size_t(b.tree)].articulation->getWakeCounter()
                                          : static_cast<PxRigidDynamic*>(b.actor)->getWakeCounter();
        s->states.push_back(state);
    }
    std::sort(s->states.begin(), s->states.end(), [](const vp_state& a, const vp_state& b) { return a.key < b.key; });
    std::sort(s->events.contacts.begin(), s->events.contacts.end(), [](const vp_contact& x, const vp_contact& y) {
        return std::make_tuple(x.a, x.b, x.position[0], x.position[1], x.position[2]) <
               std::make_tuple(y.a, y.b, y.position[0], y.position[1], y.position[2]);
    });
    std::sort(s->events.triggers.begin(), s->events.triggers.end(), [](const vp_trigger& x, const vp_trigger& y) {
        return std::make_tuple(x.trigger, x.other, x.entered) < std::make_tuple(y.trigger, y.other, y.entered);
    });
    std::sort(s->events.parted.begin(), s->events.parted.end(),
              [](const vp_pair& x, const vp_pair& y) { return std::make_tuple(x.a, x.b) < std::make_tuple(y.a, y.b); });
    s->broken.clear();
    for (Joint& j : s->joints) {
        if (!j.joint || j.reported || !(j.joint->getConstraintFlags() & PxConstraintFlag::eBROKEN)) continue;
        j.reported = true;
        s->broken.push_back(j.key);
    }
    std::sort(s->broken.begin(), s->broken.end());
}

uint32_t vp_states(vp_scene* s, const vp_state** out) {
    *out = s->states.data();
    return uint32_t(s->states.size());
}
uint32_t vp_contacts(vp_scene* s, const vp_contact** out) {
    *out = s->events.contacts.data();
    return uint32_t(s->events.contacts.size());
}
uint32_t vp_triggers(vp_scene* s, const vp_trigger** out) {
    *out = s->events.triggers.data();
    return uint32_t(s->events.triggers.size());
}
uint32_t vp_parted(vp_scene* s, const vp_pair** out) {
    *out = s->events.parted.data();
    return uint32_t(s->events.parted.size());
}
uint32_t vp_breaks(vp_scene* s, const uint64_t** keys) {
    *keys = s->broken.data();
    return uint32_t(s->broken.size());
}

}  // extern "C"

namespace {

// What a query passes through: triggers, the one entity it is told to ignore, and, when asked,
// every shape made of triangles or every shape that is not.
struct Skip final : PxQueryFilterCallback {
    uint64_t ignore = 0, also = 0;
    PxQueryHitType::Enum kind = PxQueryHitType::eBLOCK;
    enum { ANY, TRIANGLES, SOLIDS } only = ANY;
    PxQueryHitType::Enum preFilter(const PxFilterData&, const PxShape* shape, const PxRigidActor* actor, PxHitFlags&) override {
        if ((shape->getFlags() & PxShapeFlag::eTRIGGER_SHAPE) || (ignore && key_of(actor) == ignore) || (also && key_of(actor) == also))
            return PxQueryHitType::eNONE;
        if (only != ANY) {
            const PxGeometryType::Enum type = shape->getGeometry().getType();
            const bool triangles = type == PxGeometryType::eTRIANGLEMESH || type == PxGeometryType::eHEIGHTFIELD;
            if (triangles != (only == TRIANGLES)) return PxQueryHitType::eNONE;
        }
        return kind;
    }
    PxQueryHitType::Enum postFilter(const PxFilterData&, const PxQueryHit&, const PxShape*, const PxRigidActor*) override {
        return kind;
    }
};

const PxQueryFlags EVERYTHING = PxQueryFlag::eSTATIC | PxQueryFlag::eDYNAMIC | PxQueryFlag::ePREFILTER;

// The normal of a hit of the prism on triangles. The prism cannot tell a direction finer than its
// sides, and now and then reports one of them in place of the road's: within that angle the
// triangle's own normal is the right one.
PxVec3 road_normal(const PxSweepHit& hit) {
    if (hit.distance <= 0.0f) return hit.normal;
    const PxTransform pose = PxShapeExt::getGlobalPose(*hit.shape, *hit.actor);
    const PxGeometry& geometry = hit.shape->getGeometry();
    PxTriangle triangle;
    if (geometry.getType() == PxGeometryType::eTRIANGLEMESH)
        PxMeshQuery::getTriangle(static_cast<const PxTriangleMeshGeometry&>(geometry), pose, hit.faceIndex, triangle);
    else
        PxMeshQuery::getTriangle(static_cast<const PxHeightFieldGeometry&>(geometry), pose, hit.faceIndex, triangle);
    PxVec3 normal;
    triangle.normal(normal);
    if (normal.dot(hit.normal) < 0.0f) normal = -normal;
    return normal.dot(hit.normal) > PxCos(PxTwoPi / float(SIDES)) ? normal : hit.normal;
}

// Keeps the touching hit with the smallest key among those at the same distance.
template <class Hit>
struct Lowest final : PxHitCallback<Hit> {
    Hit buffer[16];
    Hit best;
    bool found = false;
    Lowest() : PxHitCallback<Hit>(buffer, 16) {}
    void take(const Hit& hit) {
        if (!found || hit.distance < best.distance ||
            (hit.distance == best.distance && key_of(hit.actor) < key_of(best.actor))) {
            best = hit;
            found = true;
        }
    }
    PxAgain processTouches(const Hit* hits, PxU32 count) override {
        for (PxU32 i = 0; i < count; ++i) take(hits[i]);
        return true;
    }
    void finalizeQuery() override {
        for (PxU32 i = 0; i < this->nbTouches; ++i) take(this->touches[i]);
    }
};

void write(vp_hit& out, const PxLocationHit& hit, const PxRigidActor* actor) {
    out.key = key_of(actor);
    put(out.position, hit.position);
    put(out.normal, hit.normal);
    out.distance = hit.distance;
}

PxGeometryHolder geometry(const vp_probe& p, PxQuat& turn) {
    turn = PxQuat(PxIdentity);
    if (p.kind == VP_SPHERE) return PxGeometryHolder(PxSphereGeometry(p.radius));
    if (p.kind == VP_CAPSULE) {
        turn = PxQuat(PxHalfPi, PxVec3(0.0f, 0.0f, 1.0f));
        return PxGeometryHolder(PxCapsuleGeometry(p.radius, p.half_height));
    }
    return PxGeometryHolder(PxBoxGeometry(vec(p.half)));
}

}  // namespace

extern "C" {

void vp_raycasts(vp_scene* s, const vp_ray* rays, uint32_t count, vp_hit* hits) {
    const Working working(s, 0);
    for (uint32_t i = 0; i < count; ++i) {
        const vp_ray& ray = rays[i];
        vp_hit& out = hits[i];
        out = vp_hit{};
        Skip skip;
        skip.ignore = ray.ignore;
        skip.also = ray.also;
        PxQueryFilterData data(PxFilterData(ray.layers, 0, 0, 0), EVERYTHING);
        PxRaycastBuffer closest;
        if (ray.layers == 0 || !s->scene->raycast(vec(ray.from), vec(ray.direction), ray.distance, closest,
                                                  PxHitFlag::eDEFAULT, data, &skip) || !closest.hasBlock)
            continue;
        // Several shapes can be met at the very same distance: the smallest key wins.
        skip.kind = PxQueryHitType::eTOUCH;
        Lowest<PxRaycastHit> tied;
        s->scene->raycast(vec(ray.from), vec(ray.direction), closest.block.distance, tied, PxHitFlag::eDEFAULT, data, &skip);
        const PxRaycastHit& hit = tied.found && tied.best.distance <= closest.block.distance ? tied.best : closest.block;
        write(out, hit, hit.actor);
    }
}

void vp_sweeps(vp_scene* s, const vp_probe* probe, const vp_ray* rays, uint32_t count, vp_hit* hits) {
    const Working working(s, 0);
    PxQuat turn;
    const PxGeometryHolder shape = geometry(*probe, turn);
    for (uint32_t i = 0; i < count; ++i) {
        const vp_ray& ray = rays[i];
        vp_hit& out = hits[i];
        out = vp_hit{};
        Skip skip;
        skip.ignore = ray.ignore;
        skip.also = ray.also;
        PxQueryFilterData data(PxFilterData(ray.layers, 0, 0, 0), EVERYTHING);
        const PxTransform from(vec(ray.from), turn);
        PxSweepBuffer closest;
        if (ray.layers == 0 || !s->scene->sweep(shape.any(), from, vec(ray.direction), ray.distance, closest,
                                                PxHitFlag::eDEFAULT, data, &skip) || !closest.hasBlock)
            continue;
        skip.kind = PxQueryHitType::eTOUCH;
        Lowest<PxSweepHit> tied;
        s->scene->sweep(shape.any(), from, vec(ray.direction), closest.block.distance, tied, PxHitFlag::eDEFAULT, data, &skip);
        const PxSweepHit& hit = tied.found && tied.best.distance <= closest.block.distance ? tied.best : closest.block;
        write(out, hit, hit.actor);
    }
}

uint32_t vp_overlap(vp_scene* s, const vp_probe* probe, const float at[3], uint64_t ignore, uint32_t layers,
                    uint64_t* keys, uint32_t capacity) {
    const Working working(s, 0);
    if (layers == 0) return 0;
    PxQuat turn;
    const PxGeometryHolder shape = geometry(*probe, turn);
    struct All final : PxOverlapCallback {
        PxOverlapHit buffer[64];
        std::vector<uint64_t> found;
        All() : PxOverlapCallback(buffer, 64) {}
        PxAgain processTouches(const PxOverlapHit* hits, PxU32 count) override {
            for (PxU32 i = 0; i < count; ++i) found.push_back(key_of(hits[i].actor));
            return true;
        }
        void finalizeQuery() override {
            for (PxU32 i = 0; i < nbTouches; ++i) found.push_back(key_of(touches[i].actor));
        }
    } all;
    Skip skip;
    skip.ignore = ignore;
    skip.kind = PxQueryHitType::eTOUCH;
    PxQueryFilterData data(PxFilterData(layers, 0, 0, 0), EVERYTHING);
    s->scene->overlap(shape.any(), PxTransform(vec(at), turn), all, data, &skip);
    std::sort(all.found.begin(), all.found.end());
    all.found.erase(std::unique(all.found.begin(), all.found.end()), all.found.end());
    for (size_t i = 0; i < all.found.size() && i < capacity; ++i) keys[i] = all.found[i];
    return uint32_t(all.found.size());
}

void vp_motion_of(vp_scene* s, int32_t handle, vp_motion* out) {
    const PxRigidActor* actor = s->bodies[size_t(handle)].actor;
    const PxTransform pose = actor->getGlobalPose();
    const PxRigidBody* body = actor->is<PxRigidBody>();
    const PxTransform mass_frame = body ? pose.transform(body->getCMassLocalPose()) : pose;
    *out = vp_motion{};
    put(out->centre, mass_frame.p);
    out->rotation[0] = pose.q.x, out->rotation[1] = pose.q.y, out->rotation[2] = pose.q.z, out->rotation[3] = pose.q.w;
    if (!body) return;
    put(out->linear, body->getLinearVelocity());
    put(out->angular, body->getAngularVelocity());
    if (body->getRigidBodyFlags() & PxRigidBodyFlag::eKINEMATIC) return;  // it moves, but takes no push
    out->asleep = sleeping(s, s->bodies[size_t(handle)]) ? 1 : 0;
    out->inverse_mass = body->getInvMass();
    const PxMat33 turn(mass_frame.q);
    const PxMat33 inertia = turn * PxMat33::createDiagonal(body->getMassSpaceInvInertiaTensor()) * turn.getTranspose();
    for (int column = 0; column < 3; ++column)
        for (int row = 0; row < 3; ++row) out->inverse_inertia[column * 3 + row] = inertia(row, column);
}

void vp_change_velocity(vp_scene* s, int32_t handle, const float linear[3], const float angular[3]) {
    Body& b = s->bodies[size_t(handle)];
    if (b.motion != VP_DYNAMIC) return;
    if (b.tree >= 0) {
        b.faster += vec(linear);
        b.spin += vec(angular);
        return;
    }
    PxRigidBody* body = static_cast<PxRigidBody*>(b.actor);
    body->addForce(vec(linear), PxForceMode::eVELOCITY_CHANGE);
    body->addTorque(vec(angular), PxForceMode::eVELOCITY_CHANGE);
}

void vp_shift_body(vp_scene* s, int32_t handle, const float by[3]) {
    Body& b = s->bodies[size_t(handle)];
    PxTransform pose = b.actor->getGlobalPose();
    pose.p += vec(by);
    if (b.tree < 0) {
        b.actor->setGlobalPose(pose, false);
        return;
    }
    b.pose = pose;
    b.has_pose = true;
    s->trees[size_t(b.tree)].dirty = true;
}

void vp_cast_wheel(vp_scene* s, const vp_wheel_cast* cast, vp_ground* out) {
    *out = vp_ground{};
    const PxVec3 from = vec(cast->origin), up = vec(cast->up);
    const PxVec3 along = vec(cast->direction).getNormalized();
    Skip skip;
    skip.ignore = cast->ignore;
    skip.kind = PxQueryHitType::eTOUCH;
    const PxQueryFilterData data(EVERYTHING);
    const PxHitFlags flags = PxHitFlag::ePOSITION | PxHitFlag::eNORMAL | PxHitFlag::eFACE_INDEX;

    PxLocationHit kept;
    const PxRigidActor* kept_actor = nullptr;
    const PxShape* kept_shape = nullptr;
    const auto consider = [&](const auto& hit) {
        const bool overlapping = hit.distance <= 0.0f;
        const PxVec3 normal = overlapping ? -along : hit.normal;
        if (normal.dot(up) <= cast->min_up) return;
        const float distance = overlapping ? 0.0f : hit.distance;
        // Of two surfaces at the same distance, the one with the smaller key.
        if (kept_actor && (distance > kept.distance || (distance == kept.distance && key_of(hit.actor) >= key_of(kept_actor))))
            return;
        kept.distance = distance;
        kept.position = overlapping ? from : hit.position;
        kept.normal = normal;
        kept_actor = hit.actor;
        kept_shape = hit.shape;
    };
    if (cast->kind == VP_CAST_RAY) {
        PxRaycastBufferN<32> hits;
        s->scene->raycast(from, along, cast->length, hits, flags, data, &skip);
        for (PxU32 i = 0; i < hits.getNbTouches(); ++i) consider(hits.getTouch(i));
    } else {
        PxSweepBufferN<32> hits;
        const PxTransform pose(from, PxQuat(cast->rotation[0], cast->rotation[1], cast->rotation[2], cast->rotation[3]));
        if (cast->kind == VP_CAST_SPHERE) {
            s->scene->sweep(PxSphereGeometry(cast->radius), pose, along, cast->length, hits, flags, data, &skip);
        } else {
            // PhysX's own cylinder (axis along x), with the edges rounded as Jolt rounds them.
            const float round = 0.1f * PxMin(cast->radius, cast->half_width);
            const PxConvexCoreGeometry cylinder(
                PxConvexCore::Cylinder(2.0f * (cast->half_width - round), cast->radius - round), round);
            skip.only = Skip::SOLIDS;
            s->scene->sweep(cylinder, pose, along, cast->length, hits, flags, data, &skip);
        }
        for (PxU32 i = 0; i < hits.getNbTouches(); ++i) consider(hits.getTouch(i));
        // Against triangles that cylinder finds the ground only now and then, so a prism is swept.
        if (cast->kind == VP_CAST_CYLINDER && g_cylinder) {
            PxSweepBufferN<32> on_triangles;
            const PxConvexMeshGeometry prism(g_cylinder, PxMeshScale(PxVec3(cast->half_width, cast->radius, cast->radius)));
            skip.only = Skip::TRIANGLES;
            s->scene->sweep(prism, pose, along, cast->length, on_triangles, flags, data, &skip);
            for (PxU32 i = 0; i < on_triangles.getNbTouches(); ++i) {
                PxSweepHit hit = on_triangles.getTouch(i);
                hit.normal = road_normal(hit);
                // Lying flat, the prism touches along a line, and PhysX picks any point of it: a
                // force there would twist a two-wheeler to one side. The tyre's middle is meant.
                const PxVec3 axle = pose.q.getBasisVector0();
                if (hit.distance > 0.0f && PxAbs(hit.normal.dot(axle)) < PxSin(PxTwoPi / 360.0f))
                    hit.position -= axle * (hit.position - from).dot(axle);
                consider(hit);
            }
        }
    }
    if (!kept_actor) return;
    out->key = key_of(kept_actor);
    out->distance = kept.distance;
    put(out->position, kept.position);
    put(out->normal, kept.normal);
    PxMaterial* material = nullptr;
    kept_shape->getMaterials(&material, 1);
    out->friction = material ? material->getDynamicFriction() : 1.0f;
}

void vp_shift(vp_scene* s, const float shift[3]) {
    s->scene->shiftOrigin(vec(shift));
    if (s->characters_manager) s->characters_manager->shiftOrigin(vec(shift));
}

int32_t vp_add_character(vp_scene* s, uint64_t key, const vp_character* d, const float position[3]) {
    const Working working(s, key);
    if (!s->characters_manager) {
        std::lock_guard<std::mutex> lock(g_managers_lock);
        s->characters_manager = PxCreateControllerManager(*s->scene);
    }
    PxCapsuleControllerDesc desc;
    desc.radius = d->radius;
    desc.height = d->half_height * 2.0f;
    desc.position = PxExtendedVec3(position[0], position[1], position[2]);
    desc.upDirection = vec(d->up).getNormalized();
    desc.stepOffset = d->step_height;
    // The gap it keeps to what it touches. PhysX's own 10 cm makes a character hover.
    desc.contactOffset = 0.03f;
    desc.slopeLimit = std::cos(d->slope_limit);
    desc.material = s->material(0.6f, 0.1f);
    desc.reportCallback = &s->push;
    desc.behaviorCallback = &s->ride;
    // Without this a character climbs ledges far above its step height.
    desc.climbingMode = PxCapsuleClimbingMode::eCONSTRAINED;
    PxController* controller = s->characters_manager->createController(desc);
    if (!controller) return -1;
    PxRigidDynamic* actor = controller->getActor();
    actor->userData = reinterpret_cast<void*>(key);
    PxShape* shape = nullptr;
    actor->getShapes(&shape, 1);
    if (shape) {
        const PxFilterData data(1u << (d->layer & 31u), d->ignores, 0, 0);
        shape->setSimulationFilterData(data);
        shape->setQueryFilterData(data);
    }
    int32_t handle;
    if (s->free_characters.empty()) {
        handle = int32_t(s->characters.size());
        s->characters.emplace_back();
    } else {
        handle = s->free_characters.back();
        s->free_characters.pop_back();
    }
    Character& c = s->characters[size_t(handle)];
    c.controller = controller;
    c.key = key;
    c.mask_in = 1u << (d->layer & 31u);
    c.mask_ignores = d->ignores;
    return handle;
}

void vp_remove_character(vp_scene* s, int32_t handle) {
    Character& c = s->characters[size_t(handle)];
    // Its pairs go with it, so that one made anew where it stood enters anew.
    s->events.forget(c.key);
    c.controller->release();
    c.controller = nullptr;
    s->free_characters.push_back(handle);
}

void vp_place_character(vp_scene* s, int32_t handle, const float position[3]) {
    s->characters[size_t(handle)].controller->setPosition(PxExtendedVec3(position[0], position[1], position[2]));
}

void vp_move_character(vp_scene* s, int32_t handle, const float displacement[3], float seconds, vp_moved* out) {
    const Working working(s, s->characters[size_t(handle)].key);
    Character& c = s->characters[size_t(handle)];
    Skip skip;
    skip.ignore = c.key;
    const PxFilterData data(~c.mask_ignores, 0, 0, 0);
    PxControllerFilters filters(&data, &skip);
    filters.mFilterFlags = EVERYTHING;
    s->push.seconds = seconds;
    const PxControllerCollisionFlags flags = c.controller->move(vec(displacement), 0.001f, seconds, filters);
    const PxExtendedVec3 at = c.controller->getPosition();
    out->position[0] = float(at.x), out->position[1] = float(at.y), out->position[2] = float(at.z);
    out->grounded = (flags & PxControllerCollisionFlag::eCOLLISION_DOWN) ? 1 : 0;
    out->ceiling = (flags & PxControllerCollisionFlag::eCOLLISION_UP) ? 1 : 0;
    out->sides = (flags & PxControllerCollisionFlag::eCOLLISION_SIDES) ? 1 : 0;
    out->standing_on = 0;
    PxControllerState state;
    c.controller->getState(state);
    if (out->grounded && state.touchedActor) out->standing_on = key_of(state.touchedActor);
}

}  // extern "C"
