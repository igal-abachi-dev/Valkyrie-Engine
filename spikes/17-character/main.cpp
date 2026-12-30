// A walking character on PhysX's character controller, and a camera that follows it.
#include <PxPhysicsAPI.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <vector>

using namespace physx;

static PxDefaultAllocator allocator;
static PxDefaultErrorCallback errors;
static PxPhysics* physics;
static PxDefaultCpuDispatcher* dispatcher;
static PxMaterial* material;
constexpr float DT = 1.0f / 60.0f, RADIUS = 0.35f, CYLINDER = 1.1f, GRAVITY = -9.81f;

struct Push : PxUserControllerHitReport {
    bool on = false;
    void onShapeHit(const PxControllerShapeHit& hit) override {
        PxRigidDynamic* body = hit.actor->is<PxRigidDynamic>();
        if (!on || !body || (body->getRigidBodyFlags() & PxRigidBodyFlag::eKINEMATIC) || std::abs(hit.dir.y) > 0.3f) return;
        // Through the centre: a push at the point of contact tips boxes over.
        body->addForce(PxVec3(hit.dir.x, 0, hit.dir.z) * 250.0f);
    }
    void onControllerHit(const PxControllersHit&) override {}
    void onObstacleHit(const PxControllerObstacleHit&) override {}
};

// Off: PhysX's defaults. On: what the engine should set.
static bool engine_settings = false;

// PhysX does not carry a character sideways on a moving shape unless told to.
struct Ride : PxControllerBehaviorCallback {
    PxControllerBehaviorFlags getBehaviorFlags(const PxShape&, const PxActor&) override { return PxControllerBehaviorFlag::eCCT_CAN_RIDE_ON_OBJECT; }
    PxControllerBehaviorFlags getBehaviorFlags(const PxController&) override { return PxControllerBehaviorFlags(0); }
    PxControllerBehaviorFlags getBehaviorFlags(const PxObstacle&) override { return PxControllerBehaviorFlags(0); }
};
static Ride ride;

struct World {
    PxScene* scene;
    PxControllerManager* manager;
    Push push;
    double at;  // everything is built this far along x, to test large coordinates

    explicit World(double offset = 0) : at(offset) {
        PxSceneDesc sd(physics->getTolerancesScale());
        sd.gravity = PxVec3(0, GRAVITY, 0);
        sd.cpuDispatcher = dispatcher;
        sd.filterShader = PxDefaultSimulationFilterShader;
        sd.solverType = PxSolverType::eTGS;
        scene = physics->createScene(sd);
        manager = PxCreateControllerManager(*scene);
        scene->addActor(*PxCreatePlane(*physics, PxPlane(0, 1, 0, 0), *material));
    }
    ~World() {
        manager->release();
        scene->release();
    }

    PxRigidStatic* box(float x, float y, float z, float hx, float hy, float hz, float tilt = 0) {
        PxTransform pose(PxVec3(float(at) + x, y, z), PxQuat(tilt, PxVec3(0, 0, 1)));
        PxRigidStatic* a = PxCreateStatic(*physics, pose, PxBoxGeometry(hx, hy, hz), *material);
        scene->addActor(*a);
        return a;
    }
    PxRigidDynamic* crate(float x, float y, float z, float half, float mass) {
        PxRigidDynamic* a = PxCreateDynamic(*physics, PxTransform(PxVec3(float(at) + x, y, z)), PxBoxGeometry(half, half, half), *material, 1.0f);
        PxRigidBodyExt::setMassAndUpdateInertia(*a, mass);
        a->setMaxDepenetrationVelocity(5.0f);
        scene->addActor(*a);
        return a;
    }
    void step() {
        scene->simulate(DT);
        scene->fetchResults(true);
    }
};

// The engine's side: gravity, jumping and what "on the ground" means.
struct Character {
    PxController* body;
    float fall = 0;
    bool grounded = false;

    Character(World& w, float x, float z, float feet = 0) {
        PxCapsuleControllerDesc d;
        d.radius = RADIUS;
        d.height = CYLINDER;
        d.contactOffset = 0.03f;
        d.stepOffset = 0.3f;
        d.slopeLimit = std::cos(45.0f * PxPi / 180.0f);
        d.nonWalkableMode = PxControllerNonWalkableMode::ePREVENT_CLIMBING_AND_FORCE_SLIDING;
        d.material = material;
        d.reportCallback = &w.push;
        if (engine_settings) {
            d.climbingMode = PxCapsuleClimbingMode::eCONSTRAINED;
            d.behaviorCallback = &ride;
        }
        d.position = PxExtendedVec3(w.at + x, feet + RADIUS + CYLINDER / 2 + d.contactOffset, z);
        body = w.manager->createController(d);
    }
    void move(float vx, float vz, bool jump, const PxControllerFilters& filters = PxControllerFilters()) {
        if (grounded && jump) fall = std::sqrt(2 * -GRAVITY * 1.2f);
        else if (grounded) fall = -2.0f;  // hold to the ground going down slopes and stairs
        fall += GRAVITY * DT;
        const PxControllerCollisionFlags hit = body->move(PxVec3(vx * DT, fall * DT, vz * DT), 0.0001f, DT, filters);
        grounded = hit & PxControllerCollisionFlag::eCOLLISION_DOWN;
        if (hit & PxControllerCollisionFlag::eCOLLISION_UP) fall = std::min(fall, 0.0f);
        if (grounded && fall < 0) fall = 0;
    }
    PxVec3 feet(const World& w) const {
        const PxExtendedVec3 p = body->getFootPosition();
        return PxVec3(float(p.x - w.at), float(p.y), float(p.z));
    }
};

static void check(const char* name, bool good, const char* format, double value) {
    std::printf("%-34s %-4s ", name, good ? "ok" : "FAIL");
    std::printf(format, value);
    std::printf("\n");
}

static PxVec3 walk(World& w, Character& c, float speed, int ticks, float* highest = nullptr, bool jump = false) {
    for (int t = 0; t < ticks; ++t) {
        c.move(speed, 0, jump && t == 30);
        w.step();
        if (highest) *highest = std::max(*highest, c.feet(w).y);
    }
    return c.feet(w);
}

static PxVec3 stairs(double offset) {
    World w(offset);
    for (int i = 0; i < 8; ++i) w.box(2.0f + i * 0.35f + 4.0f, 0.1f * (i + 1), 0, 4.0f, 0.1f * (i + 1), 2);
    Character c(w, 0, 0);
    return walk(w, c, 2.0f, 180);
}

static void movement() {
    {
        const PxVec3 end = stairs(0);
        check("climbs 20 cm stairs", end.y > 1.5f, "height %.2f m (8 steps = 1.60)", end.y);
    }
    {
        World w;
        w.box(3, 0.3f, 0, 1, 0.3f, 2);
        Character c(w, 0, 0);
        float highest = 0;
        walk(w, c, 2.0f, 180, &highest);
        check("stops at a 60 cm ledge", highest < 0.35f, "got up to %.2f m", highest);
    }
    for (int degrees : {30, 60}) {
        World w;
        const float a = degrees * PxPi / 180.0f;
        w.box(2 + 4 * std::cos(a), 4 * std::sin(a) - 0.2f * std::cos(a), 0, 4, 0.2f, 2, a);
        Character c(w, 0, 0);
        float highest = 0;
        walk(w, c, 2.0f, 180, &highest);
        check(degrees == 30 ? "walks up a 30 degree slope" : "cannot climb a 60 degree slope", degrees == 30 ? highest > 1.2f : highest < 0.5f,
              "height %.2f m", highest);
    }
    {
        World w;
        Character c(w, 0, 0);
        float highest = 0;
        walk(w, c, 0.0f, 120, &highest, true);
        check("jumps about 1.2 m", std::abs(highest - 1.2f) < 0.15f && c.grounded, "height %.2f m", highest);
    }
    {
        World w;
        w.box(0, 1.5f, 0, 1, 1.5f, 1);
        Character c(w, 0, 0, 3.0f);
        const PxVec3 end = walk(w, c, 2.0f, 180);
        check("walks off a 3 m roof and lands", end.y < 0.1f && c.grounded, "height %.2f m", end.y);
    }
    {
        World w;
        w.box(10, 2, 0, 0.05f, 2, 3);
        Character c(w, 0, 0);
        const PxVec3 end = walk(w, c, 70.0f, 60);
        check("70 m/s into a 10 cm wall", end.x < 10.0f, "stopped at x=%.2f", end.x);
    }
    {
        World w;
        PxRigidDynamic* platform = PxCreateDynamic(*physics, PxTransform(PxVec3(0, 0.5f, 0)), PxBoxGeometry(2, 0.2f, 2), *material, 1.0f);
        platform->setRigidBodyFlag(PxRigidBodyFlag::eKINEMATIC, true);
        w.scene->addActor(*platform);
        Character c(w, 0, 0, 0.7f);
        walk(w, c, 0.0f, 30);
        for (int t = 1; t <= 180; ++t) {
            platform->setKinematicTarget(PxTransform(PxVec3(2.0f * t * DT, 0.5f, 0)));
            c.move(0, 0, false);
            w.step();
        }
        check("rides a moving platform", std::abs(c.feet(w).x - 6.0f) < 0.5f, "moved %.2f of 6.00 m", c.feet(w).x);
    }
    for (bool pushes : {false, true}) {
        World w;
        w.push.on = pushes;
        PxRigidDynamic* crate = w.crate(1.5f, 0.3f, 0, 0.3f, 20.0f);
        Character c(w, 0, 0);
        walk(w, c, 2.0f, 180);
        const float moved = crate->getGlobalPose().p.x - 1.5f;
        if (pushes) check("pushes a 20 kg crate (our code)", moved > 2.0f && c.feet(w).x < crate->getGlobalPose().p.x, "crate moved %.2f m", moved);
        else std::printf("%-34s      crate moved %.2f m, character ends %.2f m along\n", "crate, without our push code", moved, c.feet(w).x);
    }
}

static void cameras() {
    // A walled yard with pillars; the character runs a square while the view turns.
    World w;
    for (float s : {-1.0f, 1.0f}) {
        w.box(0, 3, 10 * s, 10, 3, 0.2f);
        w.box(10 * s, 3, 0, 0.2f, 3, 10);
    }
    for (int i = -2; i <= 2; ++i)
        for (int k = -2; k <= 2; ++k)
            if (i || k) w.box(i * 3.5f, 2, k * 3.5f, 0.4f, 2, 0.4f);
    for (int swept = 0; swept < 2; ++swept) {
        Character c(w, 1.7f, 1.7f);
        const PxQueryFilterData statics(PxQueryFlag::eSTATIC);
        float length = 4.0f, biggest_out = 0;
        int inside = 0, hidden = 0;
        double cost = 0;
        constexpr int TICKS = 1800;
        for (int t = 0; t < TICKS; ++t) {
            const float heading = (t / 240 % 4) * PxPi / 2;
            c.move(std::cos(heading) * 2.5f, std::sin(heading) * 2.5f, false);
            w.step();
            const PxVec3 pivot = c.feet(w) + PxVec3(0, 1.6f, 0);
            const float yaw = t * 0.01f;
            const PxVec3 back = PxVec3(-std::cos(yaw), 0.12f, -std::sin(yaw)).getNormalized();
            float want = 4.0f;
            const auto begin = std::chrono::steady_clock::now();
            if (swept) {
                PxSweepBuffer hit;
                if (w.scene->sweep(PxSphereGeometry(0.25f), PxTransform(pivot), back, want, hit, PxHitFlag::eDEFAULT, statics)) want = hit.block.distance;
                // In at once, out gently.
                const float next = want < length ? want : std::min(want, length + 4.0f * DT);
                biggest_out = std::max(biggest_out, next - length);
                length = next;
            }
            cost += std::chrono::duration<double, std::micro>(std::chrono::steady_clock::now() - begin).count();
            const PxVec3 camera = pivot + back * (swept ? length : 4.0f);
            PxOverlapBuffer overlap;
            inside += w.scene->overlap(PxSphereGeometry(0.2f), PxTransform(camera), overlap,
                                       PxQueryFilterData(PxQueryFlag::eSTATIC | PxQueryFlag::eANY_HIT));
            PxRaycastBuffer ray;
            const PxVec3 to = camera - pivot;
            hidden += w.scene->raycast(pivot, to.getNormalized(), to.magnitude(), ray, PxHitFlag::eDEFAULT, statics);
        }
        std::printf("camera %-27s in_a_wall=%4.1f%% of_frames view_blocked=%4.1f%%%s\n", swept ? "swept sphere" : "at a fixed distance",
                    100.0 * inside / TICKS, 100.0 * hidden / TICKS, swept ? "" : "");
        if (swept) std::printf("  cost_us=%.2f per frame\n", cost / TICKS);
        c.body->release();
    }
}

// ---- Moves for a traversal game: engine code on top of the controller and scene queries.

static PxVec3 centre(const Character& c) {
    const PxExtendedVec3 p = c.body->getPosition();
    return PxVec3(float(p.x), float(p.y), float(p.z));
}
static const PxQueryFilterData fixed_only(PxQueryFlag::eSTATIC);

// A rope is a limit on distance from the anchor. The controller still does the collision,
// and the speed is whatever movement it allowed.
struct Swing {
    PxVec3 anchor, velocity = PxVec3(0);
    float length, longest = 0;
    void step(Character& c) {
        constexpr int PARTS = 4;
        const float h = DT / PARTS;
        for (int i = 0; i < PARTS; ++i) {
            const PxVec3 from = centre(c);
            velocity.y += GRAVITY * h;
            PxVec3 to = from + velocity * h;
            const PxVec3 out = to - anchor;
            if (out.magnitude() > length) to = anchor + out.getNormalized() * length;
            c.body->move(to - from, 0.0f, h, PxControllerFilters());
            velocity = (centre(c) - from) / h;
            longest = std::max(longest, (centre(c) - anchor).magnitude() - length);
        }
    }
};

static void swinging() {
    const float L = 10.0f, angle = 60.0f * PxPi / 180.0f;
    const PxVec3 anchor(0, 14, 0);
    const float start_x = -L * std::sin(angle), start_feet = 14 - L * std::cos(angle) - RADIUS - CYLINDER / 2 - 0.03f;
    {
        World w;
        Character c(w, start_x, 0, start_feet);
        Swing s{anchor, PxVec3(0), L};
        float furthest = start_x, fastest = 0;
        int when = 0;
        for (int t = 0; t < 300; ++t) {
            s.step(c);
            w.step();
            fastest = std::max(fastest, s.velocity.magnitude());
            if (centre(c).x > furthest) furthest = centre(c).x, when = t + 1;
        }
        const float reached = std::asin(std::min(1.0f, furthest / L)) * 180 / PxPi;
        check("swing: reaches the other side", reached > 57.0f, "%.1f of 60.0 degrees", reached);
        check("swing: half period", std::abs(when * DT - 3.40f) < 0.15f, "%.2f s (pendulum: 3.40)", when * DT);
        check("swing: speed at the bottom", std::abs(fastest - 9.9f) < 0.4f, "%.2f m/s (theory 9.90)", fastest);
        check("swing: rope does not stretch", s.longest < 0.05f, "longest %.3f m over", s.longest);
    }
    {
        World w;
        w.box(3, 5, 0, 0.05f, 5, 3);
        Character c(w, start_x, 0, start_feet);
        Swing s{anchor, PxVec3(0), L};
        float furthest = start_x;
        for (int t = 0; t < 300; ++t) {
            s.step(c);
            w.step();
            furthest = std::max(furthest, centre(c).x);
        }
        check("swing: stopped by a thin wall", furthest < 3.0f, "got to x=%.2f (wall at 3)", furthest);
    }
}

struct WallRun {
    float airtime = 0, distance = 0, leaving = 0, end_z = 0, on_wall = 0;
};

// Run beside a wall on the +z side and jump. On the wall, gravity is a quarter for 1.2 s.
static WallRun wall_run(bool allowed, float wall_ends, bool jump_off) {
    World w;
    const float face = RADIUS + 0.2f;
    w.box((wall_ends - 2) / 2, 4, face + 0.25f, (wall_ends + 2) / 2, 4, 0.25f);
    Character c(w, 0, 0);
    WallRun r;
    bool running = false, spent = false, left = false;
    float fall = 0, used = 0, side = 0, start = 0;
    for (int t = 0; t < 400; ++t) {
        if (t < 10) {
            c.move(7, 0, false);
        } else {
            PxRaycastBuffer hit;
            const bool wall = allowed && w.scene->raycast(centre(c), PxVec3(0, 0, 1), RADIUS + 0.35f, hit, PxHitFlag::eNORMAL, fixed_only) &&
                              std::abs(hit.block.normal.y) < 0.2f;
            if (t == 10) fall = std::sqrt(2 * -GRAVITY * 1.2f), start = c.feet(w).x;
            if (wall && !running && !spent && t > 10) running = true, fall = std::min(std::max(fall, 0.0f), 2.0f);
            if (running && (!wall || used > 1.2f)) running = false, spent = true;
            if (running && jump_off && used > 0.4f) running = false, spent = left = true, fall = 4.5f, side = -4.0f;
            fall += GRAVITY * (running ? 0.25f : 1.0f) * DT;
            if (running) used += DT, r.leaving = c.feet(w).y;
            const float towards = running ? 1.0f : left ? side : 0.0f;
            const auto flags = c.body->move(PxVec3(7 * DT, fall * DT, towards * DT), 0.0001f, DT, PxControllerFilters());
            r.airtime += DT;
            if (t > 12 && (flags & PxControllerCollisionFlag::eCOLLISION_DOWN)) break;
        }
        w.step();
    }
    r.distance = c.feet(w).x - start;
    r.end_z = c.feet(w).z;
    r.on_wall = used;
    return r;
}

static void wall_running() {
    const WallRun plain = wall_run(false, 40, false), run = wall_run(true, 40, false), ends = wall_run(true, 4, false), off = wall_run(true, 40, true);
    std::printf("plain jump: in the air %.2f s, %.1f m\n", plain.airtime, plain.distance);
    check("wall run: stays up longer", run.airtime > plain.airtime + 0.5f, "%.2f s in the air", run.airtime);
    check("wall run: covers more ground", run.distance > plain.distance + 3.0f, "%.1f m", run.distance);
    check("wall run: holds height", run.leaving > 0.5f, "%.2f m up when it ends", run.leaving);
    check("wall run: drops where wall ends", ends.on_wall < run.on_wall - 0.4f && ends.airtime < run.airtime, "%.2f s on the wall", ends.on_wall);
    check("wall run: can jump off", off.end_z < -1.0f, "landed %.2f m from the run line", -off.end_z);
}

// Is there an edge within reach ahead, with floor and room to stand beyond it?
static bool find_ledge(World& w, const Character& c, PxVec3& stand) {
    const PxVec3 feet = c.feet(w);
    PxRaycastBuffer down;
    const PxVec3 above = feet + PxVec3(RADIUS + 0.45f, 2.3f, 0);
    if (!w.scene->raycast(above, PxVec3(0, -1, 0), 1.8f, down, PxHitFlag::ePOSITION | PxHitFlag::eNORMAL, fixed_only)) return false;
    if (down.block.distance <= 0 || down.block.normal.y < 0.7f) return false;
    stand = PxVec3(above.x, down.block.position.y, feet.z);
    // The floor must carry on for a body's width, so that a thin wall is not a place to stand.
    PxRaycastBuffer beyond;
    if (!w.scene->raycast(above + PxVec3(0.25f, 0, 0), PxVec3(0, -1, 0), 1.8f, beyond, PxHitFlag::ePOSITION, fixed_only) ||
        std::abs(beyond.block.position.y - stand.y) > 0.2f)
        return false;
    const PxVec3 body = stand + PxVec3(0, RADIUS + CYLINDER / 2 + 0.05f, 0);
    PxOverlapBuffer room;
    return !w.scene->overlap(PxCapsuleGeometry(RADIUS, CYLINDER / 2), PxTransform(body, PxQuat(PxHalfPi, PxVec3(0, 0, 1))), room,
                             PxQueryFilterData(PxQueryFlag::eSTATIC | PxQueryFlag::eANY_HIT));
}

// Run at a ledge, jump, and grab the edge if the engine allows it.
static float at_ledge(float height, float depth, float ceiling, bool grab) {
    World w;
    w.box(2 + depth / 2, height / 2, 0, depth / 2, height / 2, 2);
    if (ceiling > 0) w.box(4, ceiling + 2, 0, 2, 2, 2);  // too tall to climb onto
    Character c(w, 0, 0);
    bool jumped = false;
    int climbing = 0;
    PxVec3 from, to;
    for (int t = 0; t < 240; ++t) {
        if (climbing) {
            // Up first, then over the edge: 0.4 s.
            const float a = float(++climbing) / 24;
            const PxVec3 p = a < 0.6f ? PxVec3(from.x, from.y + (to.y + 0.05f - from.y) * (a / 0.6f), from.z)
                                      : PxVec3(from.x + (to.x - from.x) * ((a - 0.6f) / 0.4f), to.y + 0.05f, from.z);
            c.body->setFootPosition(PxExtendedVec3(p.x, p.y, p.z));
            if (climbing == 24) break;
        } else {
            const bool jump = !jumped && c.grounded && c.feet(w).x > 0.6f;
            c.move(3, 0, jump);
            jumped |= jump;
            if (grab && jumped && !c.grounded && find_ledge(w, c, to)) from = c.feet(w), climbing = 1;
        }
        w.step();
    }
    return c.feet(w).y;
}

static void ledges() {
    check("ledge 2 m: not reached by jumping", at_ledge(2.0f, 2, 0, false) < 0.5f, "ends at %.2f m", at_ledge(2.0f, 2, 0, false));
    check("ledge 2 m: grab and climb", std::abs(at_ledge(2.0f, 2, 0, true) - 2.0f) < 0.15f, "ends at %.2f m", at_ledge(2.0f, 2, 0, true));
    check("ledge 3 m: grab and climb", std::abs(at_ledge(3.0f, 2, 0, true) - 3.0f) < 0.15f, "ends at %.2f m", at_ledge(3.0f, 2, 0, true));
    check("ledge 4 m: out of reach", at_ledge(4.0f, 2, 0, true) < 0.5f, "ends at %.2f m", at_ledge(4.0f, 2, 0, true));
    check("ledge with no headroom: refused", at_ledge(2.0f, 2, 3.0f, true) < 0.5f, "ends at %.2f m", at_ledge(2.0f, 2, 3.0f, true));
    check("10 cm wall top: nothing to stand on", at_ledge(2.0f, 0.1f, 0, true) < 0.5f, "ends at %.2f m", at_ledge(2.0f, 0.1f, 0, true));
}

static void far_away() {
    const PxVec3 near = stairs(0), far = stairs(100000.0);
    std::printf("stairs 100 km from the origin      end differs by %.3f m (near %.3f,%.3f far %.3f,%.3f)\n", (near - far).magnitude(), near.x, near.y,
                far.x, far.y);
}

struct NoOthers : PxControllerFilterCallback {
    bool filter(const PxController&, const PxController&) override { return false; }
};

static void crowd(int count, bool collide) {
    World w;
    for (int i = 0; i < 400; ++i) w.box((i % 20) * 6.0f - 57, 1, (i / 20) * 6.0f - 57, 0.3f, 1, 0.3f);
    std::vector<Character> people;
    for (int i = 0; i < count; ++i) people.emplace_back(w, (i % 40) * 2.7f - 53, (i / 40) * 2.7f - 53);
    NoOthers none;
    PxControllerFilters filters;
    if (!collide) filters.mCCTFilterCallback = &none;
    std::vector<double> times;
    for (int t = 0; t < 300; ++t) {
        const auto begin = std::chrono::steady_clock::now();
        for (int i = 0; i < count; ++i) people[i].move(std::cos(i + t * 0.01f) * 1.4f, std::sin(i + t * 0.01f) * 1.4f, false, filters);
        times.push_back(std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - begin).count());
        w.step();
    }
    std::sort(times.begin(), times.end());
    std::printf("characters=%-5d block_each_other=%-3s 1 thread ms p50=%.2f p99=%.2f\n", count, collide ? "yes" : "no", times[150], times[297]);
}

int main() {
    PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, allocator, errors);
    physics = PxCreatePhysics(PX_PHYSICS_VERSION, *foundation, PxTolerancesScale(), true);
    PxInitExtensions(*physics, nullptr);
    dispatcher = PxDefaultCpuDispatcherCreate(4);
    material = physics->createMaterial(0.6f, 0.6f, 0.0f);
    std::setvbuf(stdout, nullptr, _IONBF, 0);
    for (bool ours : {false, true}) {
        engine_settings = ours;
        std::printf("-- %s\n", ours ? "constrained climbing and a ride callback" : "PhysX defaults");
        movement();
    }
    cameras();
    swinging();
    wall_running();
    ledges();
    far_away();
    for (int count : {100, 1000})
        for (bool collide : {true, false}) crowd(count, collide);
}
