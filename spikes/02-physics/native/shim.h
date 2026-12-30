// One flat C interface for both native engines.
#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// shape: 0 box (half extents), 1 sphere (x = radius), 2 capsule (x = radius, y = half height)
// motion: 0 static, 1 kinematic, 2 dynamic
typedef struct BodyDesc {
    int32_t shape;
    int32_t motion;
    float half[3];
    float pos[3];
    float vel[3];
    float angvel[3];
    int32_t pinned;  // ball joint between the world point `pin` and this body
    float pin[3];
} BodyDesc;

typedef struct Params {
    float gravity[3];
    float friction;
    float restitution;
    int32_t gyro;  // ask for gyroscopic forces where the engine has them off by default
} Params;

// State is 13 floats per body: position, rotation xyzw, linear and angular velocity.
void* jolt_create(const BodyDesc* bodies, int count, const Params* params, int threads);
void jolt_step(void* w, float dt);
void jolt_state(void* w, float* out);
void jolt_set_velocity(void* w, int body, float x, float y, float z);
int jolt_save(void* w, uint8_t* out, int capacity);  // returns size needed
int jolt_restore(void* w, const uint8_t* data, int size);
int jolt_errors(void* w);
void jolt_destroy(void* w);
void jolt_weld(void* w, int a, int b);
int jolt_break_welds(void* w, float max_force, float dt);  // returns welds broken now
int jolt_add_cloth(void* w, int n, float spacing, float height);  // n*n grid, corners pinned
void jolt_cloth_state(void* w, float* out);  // 3 floats per vertex

void* b3s_create(const BodyDesc* bodies, int count, const Params* params, int threads);
void b3s_step(void* w, float dt);
void b3s_state(void* w, float* out);
void b3s_set_velocity(void* w, int body, float x, float y, float z);
int b3s_save(void* w, uint8_t* out, int capacity);
void* b3s_restore(const uint8_t* data, int size, const void* original, int threads);
void b3s_destroy(void* w);
void b3s_weld(void* w, int a, int b);
int b3s_break_welds(void* w, float max_force);
// For the building test (spike 13), Jolt and PhysX only. PHYSICS_SLEEP=1 lets resting bodies sleep.
void jolt_link(void* w, int a, int b, float x, float y, float z);  // ball joint at a world point
void jolt_release(void* w, int body);  // a held (kinematic) body becomes dynamic
int jolt_awake(void* w);
void physx_link(void* w, int a, int b, float x, float y, float z);
void physx_release(void* w, int body);
int physx_awake(void* w);

void b3s_wind(void* w, int body);  // still air with drag, applied for one step

#ifdef __cplusplus
}
#endif
