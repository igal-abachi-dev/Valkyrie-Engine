// The only door to PhysX. Plain structs and functions; no C++ type crosses it.
//
// One thread at a time works on a scene. PhysX's own tasks run wherever `submit` puts them.
// Positions are metres from the scene's origin, rotations unit quaternions (x, y, z, w),
// keys the StableId of an entity.
#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct vp_scene vp_scene;

// Hands a task to a worker thread, which calls vp_run_task with it exactly once.
typedef void (*vp_submit)(void* context, void* task);

typedef struct {
    float position[3];
    float rotation[4];
} vp_pose;

enum { VP_BOX, VP_SPHERE, VP_CAPSULE, VP_HULL, VP_MESH, VP_HEIGHT_FIELD };

typedef struct {
    uint32_t kind;
    float half[3];              // box
    float radius, half_height;  // sphere, capsule (upright)
    float offset[3];
    const float* points;        // hull, mesh: 3 floats a point
    uint32_t point_count;
    const uint32_t* indices;    // mesh: 3 a triangle
    uint32_t index_count;
    const float* heights;       // height field: rows along z, columns along x
    uint32_t columns, rows;
    float spacing;
} vp_shape;

enum { VP_STATIC, VP_KINEMATIC, VP_DYNAMIC };
enum { VP_WEIGHTLESS = 1, VP_ALWAYS_AWAKE = 2, VP_TRIGGER = 4 };

typedef struct {
    uint64_t key;
    uint32_t motion, flags;
    vp_pose pose;
    float linear[3], angular[3];
    float mass, density, linear_damping, angular_damping;
    float friction, restitution;
    uint32_t layer, ignores;
    uint32_t locks;               // PxRigidDynamicLockFlag bits
    float centre[3], inertia[3];  // of mass, used when inertia is not zero
} vp_body;

// One more shape of a body, with its own surface and layers.
typedef struct {
    vp_shape shape;
    vp_pose pose;  // on the body
    float friction, restitution;
    uint32_t layer, ignores;
} vp_part;

enum { VP_FIXED, VP_HINGE, VP_SLIDER, VP_BALL, VP_DISTANCE };

typedef struct {
    uint64_t key;
    uint32_t kind;
    int32_t first, second;      // body handles; second < 0 is the world
    vp_pose frame_first, frame_second;
    float lower, upper;         // hinge (rad), slider (m), distance (m); ball: upper is the cone
    float motor_speed, motor_force;
    float stiffness, damping;   // distance: a spring past its limits; 0 holds firm
    float break_force, break_torque;
    uint32_t contact;           // the two bodies touch each other
} vp_joint;

typedef struct {
    uint64_t key;
    int32_t handle;
    uint32_t asleep;
    vp_pose pose;
    float linear[3], angular[3];
    float time_left;
} vp_state;

typedef struct {
    uint64_t a, b;  // a < b
    float position[3], normal[3];
    float impulse;
} vp_contact;

typedef struct {
    uint64_t trigger, other;
    uint32_t entered;
} vp_trigger;

// Two things that stopped touching, the smaller key first.
typedef struct {
    uint64_t a, b;
} vp_pair;

typedef struct {
    float from[3];
    float direction[3];  // a unit vector
    float distance;
    uint64_t ignore;     // a key, or 0
    uint64_t also;       // a second key to pass through, or 0
    uint32_t layers;     // one bit a layer to hit
} vp_ray;

typedef struct {
    uint64_t key;  // 0: nothing was hit
    float position[3], normal[3];
    float distance;
} vp_hit;

typedef struct {
    uint32_t kind;  // VP_BOX, VP_SPHERE or VP_CAPSULE
    float half[3];
    float radius, half_height;
} vp_probe;

typedef struct {
    float radius, half_height;
    float step_height, slope_limit;  // slope_limit in radians
    float up[3];
    uint32_t layer, ignores;
} vp_character;

typedef struct {
    float position[3];  // of the centre of the capsule
    uint32_t grounded, ceiling, sides;
    uint64_t standing_on;
} vp_moved;

// How a body moves and how it resists being pushed, for code that works out forces itself.
typedef struct {
    float centre[3];             // of mass, in the scene
    float rotation[4];
    float linear[3], angular[3];
    float inverse_mass;          // 0 for what nothing can push
    float inverse_inertia[9];    // column by column, along the scene's axes
    uint32_t asleep;
} vp_motion;

enum { VP_CAST_RAY, VP_CAST_SPHERE, VP_CAST_CYLINDER };

typedef struct {
    uint32_t kind;
    float radius, half_width;    // the cylinder's axis is its x axis
    float origin[3], rotation[4], direction[3];
    float length;
    float up[3];
    float min_up;                // surfaces whose normal has less of `up` are passed over
    uint64_t ignore;
} vp_wheel_cast;

typedef struct {
    uint64_t key;  // 0: nothing was hit
    float position[3], normal[3];
    float distance, friction;
} vp_ground;

// NULL when PhysX cannot start.
vp_scene* vp_create(const float gravity[3], vp_submit submit, void* context, uint32_t workers);
void vp_release(vp_scene*);
// Runs one of the tasks of this world.
void vp_run_task(const vp_scene*, void* task);
enum { VP_WARNING, VP_ERROR };
// Reports `text` as PhysX would while working on this world. For tests of the reporting.
void vp_say(vp_scene*, uint32_t severity, const char* text);
// Copies the oldest message PhysX reported into `out` and forgets all of them. Returns their number.
uint32_t vp_errors(vp_scene*, char* out, uint32_t capacity, uint64_t* key);

// Returns a handle of 0 or more, or -1 when the shape cannot be made (see vp_errors).
// The body, its own shape, and `part_count` more shapes at their places on it.
int32_t vp_add_body(vp_scene*, const vp_body*, const vp_shape*, const vp_part* parts, uint32_t part_count);
void vp_remove_body(vp_scene*, int32_t handle);
void vp_set_pose(vp_scene*, int32_t handle, const vp_pose*);
void vp_set_velocity(vp_scene*, int32_t handle, const float linear[3], const float angular[3]);
// `report`: the next step's states include the body although it sleeps.
void vp_set_sleep(vp_scene*, int32_t handle, uint32_t asleep, float time_left, uint32_t report);
void vp_set_target(vp_scene*, int32_t handle, const vp_pose*);      // kinematic bodies
void vp_accelerate(vp_scene*, int32_t handle, const float acceleration[3]);  // wakes nothing
void vp_set_weightless(vp_scene*, int32_t handle, uint32_t weightless);
void vp_set_gravity(vp_scene*, const float gravity[3]);
// A change of momentum (N*s) through the centre of mass of a dynamic body, and of turning
// momentum (N*m*s) about it. Wakes it.
void vp_impulse(vp_scene*, int32_t handle, const float linear[3], const float angular[3]);

// A ragdoll: a tree of links PhysX solves in joint angles, so that no joint can come apart.
// Begin one, add its links with every parent before its children, then end it. A link's handle
// works wherever a body's does. Removing any link takes the whole tree out; the rest of its
// handles must still be removed.
int32_t vp_begin_ragdoll(vp_scene*);
// `joint` is null for the first link, the root. Its first body is this link and its second the
// parent; its kind is VP_FIXED, VP_HINGE or VP_BALL. Returns a body handle, or -1.
int32_t vp_add_link(vp_scene*, int32_t ragdoll, const vp_body*, const vp_shape*, const vp_part* parts,
                    uint32_t part_count, int32_t parent, const vp_joint* joint);
void vp_end_ragdoll(vp_scene*, int32_t ragdoll);

int32_t vp_add_joint(vp_scene*, const vp_joint*);
void vp_remove_joint(vp_scene*, int32_t handle);

void vp_simulate(vp_scene*, float seconds);
uint32_t vp_ready(vp_scene*);
void vp_fetch(vp_scene*);  // waits when not ready

// The results of the last step, valid until the next call that changes the scene.
uint32_t vp_states(vp_scene*, const vp_state** out);       // dynamic bodies awake or just asleep
uint32_t vp_contacts(vp_scene*, const vp_contact** out);   // sorted by a, b
uint32_t vp_triggers(vp_scene*, const vp_trigger** out);   // sorted by trigger, other
uint32_t vp_parted(vp_scene*, const vp_pair** out);        // contacts that ended, sorted by a, b
uint32_t vp_breaks(vp_scene*, const uint64_t** keys);      // joints broken, sorted

void vp_raycasts(vp_scene*, const vp_ray* rays, uint32_t count, vp_hit* hits);
void vp_sweeps(vp_scene*, const vp_probe*, const vp_ray* rays, uint32_t count, vp_hit* hits);
// Writes up to `capacity` keys, sorted, of what the probe at `at` overlaps; returns how many there are.
uint32_t vp_overlap(vp_scene*, const vp_probe*, const float at[3], uint64_t ignore, uint32_t layers,
                    uint64_t* keys, uint32_t capacity);

void vp_motion_of(vp_scene*, int32_t handle, vp_motion* out);
// Adds to how a dynamic body moves, and wakes it.
void vp_change_velocity(vp_scene*, int32_t handle, const float linear[3], const float angular[3]);
// Moves a body without giving it speed.
void vp_shift_body(vp_scene*, int32_t handle, const float by[3]);
// The nearest surface under a wheel.
void vp_cast_wheel(vp_scene*, const vp_wheel_cast*, vp_ground* out);

// Moves every position by -shift, as when the origin moves by +shift.
void vp_shift(vp_scene*, const float shift[3]);

int32_t vp_add_character(vp_scene*, uint64_t key, const vp_character*, const float position[3]);
void vp_remove_character(vp_scene*, int32_t handle);
void vp_place_character(vp_scene*, int32_t handle, const float position[3]);
void vp_move_character(vp_scene*, int32_t handle, const float displacement[3], float seconds, vp_moved* out);

#ifdef __cplusplus
}
#endif
